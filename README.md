# qexed-pumpkin-worldgen

基于 [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin) 世界生成流水线的 qexed 可选世界生成插件（**GPL-3.0-only**）。

本仓库是独立的 GPL 侧服务/二进制：fork 了 Pumpkin 的世界生成代码，通过 stdin/stdout 长度前缀帧协议对外提供 26.4.1（协议 779）命名 NBT 区块。qexed 本体（MIT）只包含通用的外部进程插件加载器与协议客户端（`qexed_plugin::process`），**不链接、不包含任何 Pumpkin 源码或头文件**；本插件完全通过 qexed 的 `plugins/` 目录接入，无需修改 qexed 代码。

## 来源与许可证

- 上游：`Pumpkin-MC/Pumpkin`，`https://github.com/Pumpkin-MC/Pumpkin`
- fork 基线：`731287dd6026db5f6c08bdb7b02aa05897bc4307`（`0.3.0+26.4.1-26.70`，2026-12-24）
- 上游主许可证：`GPL-3.0-only`，原件保留在根目录 [`LICENSE`](LICENSE)
- 复制并保留的 crate：`pumpkin-codecs`、`pumpkin-config`、`pumpkin-data`、`pumpkin-datafix`、`pumpkin-nbt`、`pumpkin-util`、`pumpkin-world`、`pumpkin-worldgen-api`、`pumpkin-worldgen-math`
- `pumpkin-worldgen-api` / `pumpkin-worldgen-math` 的 `Cargo.toml` 仍保留上游 `MIT OR Apache-2.0` 声明；整个 fork 组合作品按 `GPL-3.0-only` 分发，详见 [`NOTICE.md`](NOTICE.md)
- 官方 26.4.1 数据包（`assets/datapack/data`）从 Mojang 官方 server jar 提取，用于 `pumpkin-data` 代码生成与运行时世界生成；相关资源权利归 Mojang/上游项目，见 `assets/NOTICE.md`
- 翻译与 bedrock 资源（`assets/translations`、`assets/en_us_*.json`、`assets/converted*` 等）随上游复制，遵循上游许可与归属

### 相对上游的修改

1. 仅保留世界生成所需 9 个 crate，裁剪了工作区成员与 release profile 中未复制的包；`Cargo.lock` 重新生成。
2. 新增 `crates/qexed-pumpkin-worldgen`（GPL-3.0-only）：
   - 加载/缓存 `get_world_gen(seed, dimension)` 生成器；
   - 调用 `pumpkin_world::chunk_system::generate_single_chunk(..., StagedChunkEnum::Full)` 生成完整区块；
   - 用 `ChunkData::to_bytes()` 输出 26.4.1 命名 NBT；
   - 提供 stdin/stdout 二进制帧 IPC 服务与协议编解码/单元测试（见下）。
3. 补齐 `assets/` 运行与编译所需资源（官方 26.4.1 数据包、翻译、测试资源等）。

## 协议（v1，全部整数为 little-endian）

帧布局：

```
frame  = u32 body_len (little-endian) + body[body_len]
请求 body = u8 version(=1) + u32 seq + u8 op + payload
响应 body = u8 version(=1) + u32 seq + u8 status + payload
```

- `body_len` 不超过 `MAX_FRAME_BYTES = 64 MiB`。
- `op`：
  - `1` Ping：无负载；成功响应负载为空。
  - `2` GenerateChunk：负载为 `i64 seed` + `u16 dim_len` + UTF-8 维度 id + `i32 chunk_x` + `i32 chunk_z`；成功响应负载为完整 26.4.1 命名 NBT 字节。
  - `3` Shutdown：无负载；成功响应后服务退出。
- `status`：`0` 成功；`1` 失败，响应负载为 UTF-8 错误信息。
- 服务端支持维度：`minecraft:overworld` / `minecraft:the_nether` / `minecraft:the_end`（也接受 `overworld` / `nether` / `end`）；任意合法 `namespace:path` 自定义维度（如 `qexed:xiangqi_lobby`）会以独立缓存键回退使用 Overworld 生成器，非法维度名仍返回错误。
- stdin/stdout 仅传输协议帧；日志与错误只写 stderr；单连接串行处理，请求 `seq` 原样回显。

## 构建

要求 Rust 1.97+（本仓库开发环境 rustc 1.98.1）。

```powershell
cargo build --release -p qexed-pumpkin-worldgen
# 产物：target/release/qexed-pumpkin-worldgen(.exe)
```

说明：

- `crates/pumpkin-data/build.rs` 在 `assets/datapack/data/minecraft` 已存在时不会联网下载；否则会下载 Minecraft 26.4.1 server jar 并提取数据包，也可设置 `PUMPKIN_MINECRAFT_SERVER_JAR` 指向本地 server jar。
- 本仓库已包含提取好的官方 26.4.1 数据包。

运行测试（含协议往返与一次真实区块生成）：

```powershell
cargo test -p qexed-pumpkin-worldgen --lib
```

## 在 qexed 中启用（可选插件，无需修改 qexed 本体）

qexed 的 `PluginManager` 内置通用外部进程插件加载器（`runtime = "process"`，MIT 侧仅包含协议客户端，不含任何 Pumpkin 代码）。本插件就是一个插件目录：

```text
<QEXED_ROOT>/plugins/qexed-pumpkin-worldgen/
  plugin.toml                  # 本仓库 plugin/plugin.toml
  qexed-pumpkin-worldgen.exe
```

一键安装（自动构建 release 并复制到同级 `qexed_r1/plugins/`）：

```powershell
.\install.ps1                 # 或 -QexedRoot E:\code\qexed_r1 / -PluginsDir <plugins 目录> / -Build
```

也可以手动把 `plugin/plugin.toml` 和构建好的二进制一起复制到 qexed 的 `plugins/qexed-pumpkin-worldgen/` 目录，然后直接启动 `qexed_server`，**不需要设置环境变量，也不需要改动 qexed 的任何代码**：

- `plugin.toml` 声明 `runtime = "process"`、`entry = "qexed-pumpkin-worldgen"`（相对插件目录解析，自动补平台 `.exe`）以及依赖 `qexed.world.vanilla`；
- qexed 发现后启动本进程，Ping 成功即通过 `CoreSdk::switch_chunk` 切换主区块引擎（`EngineMode::Optimized`），原版仍作为回退引擎；启动日志中 `enabled` 计数会增加 1；
- 删除/重命名插件目录即恢复默认原版世界生成；运行期禁用插件时自动回退原版并优雅关闭子进程（2 秒超时后强杀）；
- 种子/维度跟随 qexed 的 `QEXED_WORLD_SEED`（默认 `12345`）与 `QEXED_WORLD_DIMENSION`（默认 `minecraft:overworld`），在每次 GenerateChunk 请求中传给本进程；
- 不需要任何 `QEXED_PUMPKIN_*` 环境变量。

## 性能与限制

- 每次 GenerateChunk 调用 `generate_single_chunk(..., StagedChunkEnum::Full)`；Full 阶段会推进 3×3 邻域的群系、结构、噪声、地表、雕刻、特征、光照、生成点等完整阶段，单次调用开销明显大于 qexed 默认原版优化引擎。
- 子进程对 `(seed, dimension)` 的生成器做缓存；请求串行处理，桥接客户端在子进程异常退出后下次调用自动重启。
- 当前未做区块生成结果缓存/批量流水线/服务端持久化（生成的方块改动仍由 qexed `PlayWorld` 管理），后续可扩展。
