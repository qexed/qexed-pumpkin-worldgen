//! `qexed-pumpkin-worldgen` 独立 IPC 服务入口。
//!
//! stdin/stdout 仅承载长度前缀二进制协议帧；日志与错误只写 stderr。

use std::io::{self, BufReader, BufWriter};
use std::process::ExitCode;

use qexed_pumpkin_worldgen::{
    ChunkGeneratorService, Request, Response, decode_request, encode_response, read_frame,
    write_frame,
};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("qexed-pumpkin-worldgen: {err}");
            ExitCode::FAILURE
        }
    }
}

fn write_response<W: io::Write>(writer: &mut W, response: &Response) -> Result<(), String> {
    let payload = encode_response(response);
    write_frame(writer, &payload).map_err(|err| format!("write response frame: {err}"))
}

fn run() -> Result<(), String> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = BufWriter::new(stdout.lock());
    let mut service = ChunkGeneratorService::new();

    loop {
        let frame = read_frame(&mut reader).map_err(|err| format!("read request frame: {err}"))?;
        let Some(frame) = frame else {
            break;
        };
        let request = match decode_request(&frame) {
            Ok(request) => request,
            Err(err) => {
                write_response(&mut writer, &Response::error(0, err))?;
                continue;
            }
        };
        let seq = request.seq();
        let (response, shutdown) = match request {
            Request::Ping { .. } => (Response::ok(seq, Vec::new()), false),
            Request::GenerateChunk {
                seed,
                dimension,
                chunk_x,
                chunk_z,
                ..
            } => match service.generate_nbt(seed, &dimension, chunk_x, chunk_z) {
                Ok(nbt) => (Response::ok(seq, nbt), false),
                Err(err) => (Response::error(seq, err), false),
            },
            Request::Shutdown { .. } => (Response::ok(seq, Vec::new()), true),
        };
        write_response(&mut writer, &response)?;
        if shutdown {
            break;
        }
    }
    Ok(())
}
