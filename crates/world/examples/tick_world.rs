//! Loads a world folder in the integrated server, ticks it for N seconds, then stops and saves.
//! Live check: run it on a copy of a vanilla world, then open the copy in vanilla 1.8.9.
//! Usage: `cargo run -p world --example tick_world -- <world> <seconds>`

use std::{env, process::ExitCode, thread, time::Duration};

use world::server::Server;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    let (Some(dir), Some(Ok(secs))) = (args.get(1), args.get(2).map(|s| s.parse::<u64>())) else {
        eprintln!("usage: tick_world <world> <seconds>");
        return ExitCode::FAILURE;
    };
    let server = match Server::start(dir) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("tick_world: load {dir}: {e}");
            return ExitCode::FAILURE;
        }
    };
    thread::sleep(Duration::from_secs(secs));
    match server.stop() {
        Ok(s) => {
            println!(
                "ticks {} in {:.2}s: {:.2} TPS, max tick {:?}, {} chunks, DayTime {} -> {}",
                s.ticks,
                s.elapsed.as_secs_f64(),
                s.tps(),
                s.max_tick,
                s.chunks,
                s.start_time,
                s.end_time
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("tick_world: save {dir}: {e}");
            ExitCode::FAILURE
        }
    }
}
