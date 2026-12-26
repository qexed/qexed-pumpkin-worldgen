//! `qexed-pumpkin-worldgen`: GPL-3.0 独立世界生成 IPC 服务。
//!
//! 本 crate 复用 Pumpkin（GPL-3.0-only）的 `pumpkin-world` 世界生成流水线，
//! 通过 stdin/stdout 长度前缀帧协议为 qexed 提供可选区块生成后端。
//! 协议与 qexed 侧 MIT 桥接器 `qexed-world-pumpkin-bridge` 保持独立实现，
//! 仅交换最终 26.4.1 命名 NBT 字节，不共享源码、头文件或内部结构。
//!
//! 帧布局（全部整数为 little-endian）：
//! - 帧 = `u32 body_len` + body（`body_len` 不含这 4 字节，上限 [`MAX_FRAME_BYTES`]）
//! - 请求 body = `u8 version` + `u32 seq` + `u8 op` + 请求负载
//! - 响应 body = `u8 version` + `u32 seq` + `u8 status` + 响应负载
//!
//! 操作码：
//! - `1` Ping：无负载，成功响应负载为空
//! - `2` GenerateChunk：`i64 seed` + `u16 dim_len` + UTF-8 维度 id + `i32 chunk_x` +
//!   `i32 chunk_z`；成功响应负载为 26.4.1 命名 NBT 字节
//! - `3` Shutdown：无负载，成功响应后服务退出
//!
//! `status = 0` 表示成功；`status = 1` 表示失败，响应负载为 UTF-8 错误信息。

use std::collections::HashMap;
use std::io::{self, Read, Write};

use pumpkin_data::BlockStateId;
use pumpkin_data::dimension::Dimension;
use pumpkin_util::world_seed::Seed;
use pumpkin_world::chunk::format::anvil::SingleChunkDataSerializer;
use pumpkin_world::chunk_system::{Chunk, StagedChunkEnum, generate_single_chunk};
use pumpkin_world::generation::generator::WorldGenerator;
use pumpkin_world::generation::get_world_gen;
use pumpkin_world::world::WorldPortalExt;

/// 协议版本。
pub const PROTOCOL_VERSION: u8 = 1;
/// 单帧最大字节数（防止异常长度导致内存膨胀）。
pub const MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;

/// Ping 操作码。
pub const OP_PING: u8 = 1;
/// GenerateChunk 操作码。
pub const OP_GENERATE: u8 = 2;
/// Shutdown 操作码。
pub const OP_SHUTDOWN: u8 = 3;

/// 成功状态码。
pub const STATUS_OK: u8 = 0;
/// 失败状态码（负载为 UTF-8 错误信息）。
pub const STATUS_ERROR: u8 = 1;

/// 服务支持的维度。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DimensionKind {
    /// 主世界。
    Overworld,
    /// 下界。
    Nether,
    /// 末地。
    End,
    /// 合法 `namespace:path` 自定义维度；生成时回退 Overworld 生成器。
    Custom(String),
}

impl DimensionKind {
    /// 解析维度 id（完整 `minecraft:` 前缀、常见短名或合法 `namespace:path` 自定义维度）。
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim() {
            "minecraft:overworld" | "overworld" => Ok(Self::Overworld),
            "minecraft:the_nether" | "the_nether" | "nether" => Ok(Self::Nether),
            "minecraft:the_end" | "the_end" | "end" => Ok(Self::End),
            other if is_custom_dimension_key(other) => {
                Ok(Self::Custom(other.to_ascii_lowercase()))
            }
            other => Err(format!("unsupported dimension `{other}`")),
        }
    }

    /// 规范化维度名。
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Overworld => "minecraft:overworld",
            Self::Nether => "minecraft:the_nether",
            Self::End => "minecraft:the_end",
            Self::Custom(key) => key.as_str(),
        }
    }

    fn to_pumpkin(self) -> Dimension {
        match self {
            Self::Overworld | Self::Custom(_) => Dimension::OVERWORLD,
            Self::Nether => Dimension::THE_NETHER,
            Self::End => Dimension::THE_END,
        }
    }
}

/// Minecraft 资源位置键 `namespace:path`（自定义维度必须显式给出命名空间）。
fn is_custom_dimension_key(raw: &str) -> bool {
    let Some((namespace, path)) = raw.split_once(':') else {
        return false;
    };
    if namespace.is_empty()
        || path.is_empty()
        || path.starts_with('/')
        || path.ends_with('/')
        || path.contains("..")
    {
        return false;
    }
    let valid_namespace = |ch: char| {
        ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '_' | '-' | '.')
    };
    let valid_path = |ch: char| valid_namespace(ch) || ch == '/';
    namespace.chars().all(valid_namespace) && path.chars().all(valid_path)
}

/// 请求消息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// 健康检查。
    Ping {
        /// 请求序号。
        seq: u32,
    },
    /// 生成一个完整区块并返回命名 NBT。
    GenerateChunk {
        /// 请求序号。
        seq: u32,
        /// 世界种子（按位转换为 Pumpkin `Seed` 的 `u64`）。
        seed: i64,
        /// 维度 id。
        dimension: String,
        /// 区块 X 坐标。
        chunk_x: i32,
        /// 区块 Z 坐标。
        chunk_z: i32,
    },
    /// 优雅退出。
    Shutdown {
        /// 请求序号。
        seq: u32,
    },
}

impl Request {
    /// 请求序号。
    #[must_use]
    pub const fn seq(&self) -> u32 {
        match self {
            Self::Ping { seq } | Self::GenerateChunk { seq, .. } | Self::Shutdown { seq } => *seq,
        }
    }
}

/// 响应消息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    /// 对应的请求序号。
    pub seq: u32,
    /// 状态码（0 成功 / 1 失败）。
    pub status: u8,
    /// 响应负载。
    pub body: Vec<u8>,
}

impl Response {
    /// 成功响应。
    #[must_use]
    pub fn ok(seq: u32, body: Vec<u8>) -> Self {
        Self {
            seq,
            status: STATUS_OK,
            body,
        }
    }

    /// 失败响应。
    #[must_use]
    pub fn error(seq: u32, message: impl Into<String>) -> Self {
        Self {
            seq,
            status: STATUS_ERROR,
            body: message.into().into_bytes(),
        }
    }

    /// 是否成功。
    #[must_use]
    pub const fn is_ok(&self) -> bool {
        self.status == STATUS_OK
    }
}

fn push_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_i32(out: &mut Vec<u8>, value: i32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_i64(out: &mut Vec<u8>, value: i64) {
    out.extend_from_slice(&value.to_le_bytes());
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    const fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| "frame offset overflow".to_string())?;
        let slice = self
            .data
            .get(self.pos..end)
            .ok_or_else(|| "truncated frame".to_string())?;
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, String> {
        let bytes = self.take(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn u32(&mut self) -> Result<u32, String> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn i32(&mut self) -> Result<i32, String> {
        let bytes = self.take(4)?;
        Ok(i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn i64(&mut self) -> Result<i64, String> {
        let bytes = self.take(8)?;
        Ok(i64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]))
    }

    fn utf8(&mut self, len: usize) -> Result<String, String> {
        let bytes = self.take(len)?;
        String::from_utf8(bytes.to_vec()).map_err(|err| format!("invalid UTF-8: {err}"))
    }

    fn rest(&self) -> &'a [u8] {
        self.data.get(self.pos..).unwrap_or(&[])
    }

    fn is_empty(&self) -> bool {
        self.pos >= self.data.len()
    }
}

/// 编码请求 body（不含帧长度前缀）。
#[must_use]
pub fn encode_request(request: &Request) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(PROTOCOL_VERSION);
    match request {
        Request::Ping { seq } => {
            push_u32(&mut out, *seq);
            out.push(OP_PING);
        }
        Request::GenerateChunk {
            seq,
            seed,
            dimension,
            chunk_x,
            chunk_z,
        } => {
            push_u32(&mut out, *seq);
            out.push(OP_GENERATE);
            push_i64(&mut out, *seed);
            let bytes = dimension.as_bytes();
            let len = u16::try_from(bytes.len()).unwrap_or(u16::MAX);
            push_u16(&mut out, len);
            out.extend_from_slice(&bytes[..usize::from(len)]);
            push_i32(&mut out, *chunk_x);
            push_i32(&mut out, *chunk_z);
        }
        Request::Shutdown { seq } => {
            push_u32(&mut out, *seq);
            out.push(OP_SHUTDOWN);
        }
    }
    out
}

/// 解码请求 body（不含帧长度前缀）。
pub fn decode_request(payload: &[u8]) -> Result<Request, String> {
    let mut cursor = Cursor::new(payload);
    let version = cursor.u8()?;
    if version != PROTOCOL_VERSION {
        return Err(format!(
            "unsupported protocol version {version} (expected {PROTOCOL_VERSION})"
        ));
    }
    let seq = cursor.u32()?;
    let op = cursor.u8()?;
    let request = match op {
        OP_PING => Request::Ping { seq },
        OP_GENERATE => {
            let seed = cursor.i64()?;
            let len = usize::from(cursor.u16()?);
            let dimension = cursor.utf8(len)?;
            let chunk_x = cursor.i32()?;
            let chunk_z = cursor.i32()?;
            Request::GenerateChunk {
                seq,
                seed,
                dimension,
                chunk_x,
                chunk_z,
            }
        }
        OP_SHUTDOWN => Request::Shutdown { seq },
        other => return Err(format!("unknown opcode {other}")),
    };
    if !cursor.is_empty() {
        return Err("trailing bytes in request frame".to_string());
    }
    Ok(request)
}

/// 编码响应 body（不含帧长度前缀）。
#[must_use]
pub fn encode_response(response: &Response) -> Vec<u8> {
    let mut out = Vec::with_capacity(response.body.len() + 6);
    out.push(PROTOCOL_VERSION);
    push_u32(&mut out, response.seq);
    out.push(response.status);
    out.extend_from_slice(&response.body);
    out
}

/// 解码响应 body（不含帧长度前缀）。
pub fn decode_response(payload: &[u8]) -> Result<Response, String> {
    let mut cursor = Cursor::new(payload);
    let version = cursor.u8()?;
    if version != PROTOCOL_VERSION {
        return Err(format!(
            "unsupported protocol version {version} (expected {PROTOCOL_VERSION})"
        ));
    }
    let seq = cursor.u32()?;
    let status = cursor.u8()?;
    let body = cursor.rest().to_vec();
    Ok(Response { seq, status, body })
}

/// 写入一个长度前缀帧并刷新。
pub fn write_frame<W: Write>(writer: &mut W, payload: &[u8]) -> io::Result<()> {
    let len = u32::try_from(payload.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "frame too large"))?;
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(payload)?;
    writer.flush()
}

/// 读取一个长度前缀帧；流在帧边界正常结束时返回 `None`。
pub fn read_frame<R: Read>(reader: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut len_bytes = [0u8; 4];
    match reader.read_exact(&mut len_bytes) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(err) => return Err(err),
    }
    let len = u32::from_le_bytes(len_bytes) as usize;
    if len > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("frame length {len} exceeds limit {MAX_FRAME_BYTES}"),
        ));
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;
    Ok(Some(payload))
}

struct ChunkBlockRegistry;

impl WorldPortalExt for ChunkBlockRegistry {
    fn can_place_at(
        &self,
        _block: &pumpkin_data::Block,
        _state: &pumpkin_data::BlockState,
        _block_accessor: &dyn pumpkin_world::world::BlockAccessor,
        _block_pos: &pumpkin_util::math::position::BlockPos,
    ) -> bool {
        true
    }

    fn mirror(
        &self,
        block: &pumpkin_data::Block,
        state_id: BlockStateId,
        mirror: pumpkin_data::Mirror,
    ) -> &'static pumpkin_data::BlockState {
        block.mirror(state_id, mirror)
    }

    fn rotate(
        &self,
        block: &pumpkin_data::Block,
        state_id: BlockStateId,
        rotation: pumpkin_data::Rotation,
    ) -> &'static pumpkin_data::BlockState {
        block.rotate(state_id, rotation)
    }

    fn spawn_mobs_for_chunk_generation(
        &self,
        _cache: &mut dyn pumpkin_world::generation::proto_chunk::GenerationCache,
        _biome: &'static pumpkin_data::chunk::Biome,
        _chunk_x: i32,
        _chunk_z: i32,
    ) {
    }
}

/// 使用已初始化的 Pumpkin 世界生成器生成单个完整区块的 26.4.1 命名 NBT。
pub fn generate_chunk_nbt(
    generator: &WorldGenerator,
    chunk_x: i32,
    chunk_z: i32,
) -> Result<Vec<u8>, String> {
    static BLOCK_REGISTRY: ChunkBlockRegistry = ChunkBlockRegistry;
    let chunk = generate_single_chunk(
        generator,
        &BLOCK_REGISTRY,
        chunk_x,
        chunk_z,
        StagedChunkEnum::Full,
    );
    let Chunk::Level(chunk) = chunk else {
        return Err("Pumpkin generation did not produce a full level chunk".to_string());
    };
    let bytes = chunk
        .to_bytes()
        .map_err(|err| format!("serialize chunk NBT: {err}"))?;
    Ok(bytes.to_vec())
}

/// 世界生成服务：按 `(seed, dimension)` 缓存生成器。
#[derive(Default)]
pub struct ChunkGeneratorService {
    generators: HashMap<(i64, DimensionKind), Box<WorldGenerator>>,
}

impl ChunkGeneratorService {
    /// 创建空服务。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 生成指定种子/维度/坐标的区块，返回 26.4.1 命名 NBT 字节。
    pub fn generate_nbt(
        &mut self,
        seed: i64,
        dimension: &str,
        chunk_x: i32,
        chunk_z: i32,
    ) -> Result<Vec<u8>, String> {
        let kind = DimensionKind::parse(dimension)?;
        let pumpkin_dimension = kind.clone().to_pumpkin();
        let generator = self.generators.entry((seed, kind)).or_insert_with(|| {
            get_world_gen(
                Seed(seed as u64),
                pumpkin_dimension,
                false,
                Vec::new(),
                String::new(),
            )
        });
        generate_chunk_nbt(generator.as_ref(), chunk_x, chunk_z)
    }

    /// 已缓存的生成器数量。
    #[must_use]
    pub fn generator_count(&self) -> usize {
        self.generators.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_round_trips() {
        let request = Request::GenerateChunk {
            seq: 7,
            seed: -12345,
            dimension: "minecraft:overworld".to_string(),
            chunk_x: -3,
            chunk_z: 16,
        };
        let bytes = encode_request(&request);
        let decoded = decode_request(&bytes).expect("decode request");
        assert_eq!(decoded, request);
    }

    #[test]
    fn response_round_trips() {
        let response = Response::ok(9, vec![1, 2, 3, 4]);
        let bytes = encode_response(&response);
        let decoded = decode_response(&bytes).expect("decode response");
        assert_eq!(decoded, response);
        assert!(decoded.is_ok());
    }

    #[test]
    fn rejects_bad_version_and_unknown_dimension() {
        let mut bytes = encode_request(&Request::Ping { seq: 1 });
        bytes[0] = 99;
        assert!(decode_request(&bytes).is_err());
        assert_eq!(
            DimensionKind::parse("minecraft:the_end").expect("end"),
            DimensionKind::End
        );
        assert!(matches!(
            DimensionKind::parse("custom:dimension"),
            Ok(DimensionKind::Custom(_))
        ));
        // 非法短名/空命名空间/非法路径仍报错。
        assert!(DimensionKind::parse("invalid").is_err());
        assert!(DimensionKind::parse("qexed:").is_err());
        assert!(DimensionKind::parse(":lobby").is_err());
        assert!(DimensionKind::parse("Qexed:Lobby").is_err());
        assert!(DimensionKind::parse("qexed:../escape").is_err());
    }

    #[test]
    fn frame_round_trips_and_rejects_oversized_length() {
        let mut buffer = Vec::new();
        write_frame(&mut buffer, b"hello").expect("write frame");
        let mut cursor = &buffer[..];
        let frame = read_frame(&mut cursor)
            .expect("read frame")
            .expect("frame present");
        assert_eq!(frame, b"hello");
        assert!(read_frame(&mut cursor).expect("eof frame").is_none());

        let oversized = ((MAX_FRAME_BYTES as u32) + 1).to_le_bytes();
        let mut cursor = &oversized[..];
        assert!(read_frame(&mut cursor).is_err());
    }

    #[test]
    fn generates_overworld_chunk_nbt() {
        let mut service = ChunkGeneratorService::new();
        let nbt = service
            .generate_nbt(12345, "minecraft:overworld", 0, 0)
            .expect("generate overworld chunk");
        assert!(
            nbt.len() > 4096,
            "chunk NBT is unexpectedly small: {}",
            nbt.len()
        );
        assert_eq!(service.generator_count(), 1);
        if let Ok(path) = std::env::var("QEXED_PUMPKIN_SAMPLE_NBT") {
            std::fs::write(path, &nbt).expect("write sample chunk NBT");
        }
    }

    #[test]
    fn generates_three_vanilla_dimensions() {
        let mut service = ChunkGeneratorService::new();
        for dimension in [
            "minecraft:overworld",
            "minecraft:the_nether",
            "minecraft:the_end",
        ] {
            let nbt = service
                .generate_nbt(12345, dimension, 0, 0)
                .expect("generate vanilla dimension chunk");
            assert!(
                nbt.len() > 4096,
                "{dimension} chunk NBT is unexpectedly small: {}",
                nbt.len()
            );
        }
        assert_eq!(service.generator_count(), 3);
    }

    #[test]
    fn custom_dimensions_fall_back_to_overworld_generator() {
        let mut service = ChunkGeneratorService::new();
        let overworld = service
            .generate_nbt(12345, "minecraft:overworld", 0, 0)
            .expect("generate overworld chunk");
        // Pumpkin 的 NBT 复合标签序列化顺序不稳定（HashMap 迭代），因此只校验
        // 回退维度枚举、长度与完整状态，而不逐字节比较两次序列化结果。
        for dimension in [
            "qexed:xiangqi_lobby",
            "qexed:chess_lobby",
            "qexed:xiangqi_game",
            "acme:arena",
        ] {
            let kind = DimensionKind::parse(dimension).expect("valid custom dimension");
            assert_eq!(kind.as_str(), dimension);
            assert_eq!(kind.to_pumpkin(), Dimension::OVERWORLD);
            let nbt = service
                .generate_nbt(12345, dimension, 0, 0)
                .expect("generate custom dimension chunk");
            assert_eq!(
                nbt.len(),
                overworld.len(),
                "{dimension} must produce an overworld-equivalent chunk"
            );
            assert!(
                nbt.windows(b"minecraft:full".len())
                    .any(|window| window == b"minecraft:full"),
                "{dimension} must produce a full level chunk"
            );
        }
        // 不同自定义维度按请求键隔离缓存，共 1 主世界 + 4 自定义生成器。
        assert_eq!(service.generator_count(), 5);
        assert!(service.generate_nbt(12345, "invalid", 0, 0).is_err());
        assert_eq!(service.generator_count(), 5);
    }
}
