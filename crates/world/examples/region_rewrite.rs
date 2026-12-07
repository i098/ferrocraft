//! Reads every `.mca` file in a region folder and writes it back with `world::region`.
//! Live check: run it on a copy of a vanilla world, then open the copy in vanilla 1.8.9.
//! Usage: `cargo run -p world --example region_rewrite -- <world>/region`

use std::{env, fs, io, process::ExitCode};

use world::region::Region;

fn rewrite(dir: &str) -> io::Result<usize> {
    let mut chunks = 0;
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "mca") {
            let named = |e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", path.display()));
            let region = Region::read(&fs::read(&path)?).map_err(named)?;
            chunks += (0..32)
                .flat_map(|z| (0..32).map(move |x| (x, z)))
                .filter(|&(x, z)| region.chunk(x, z).is_some())
                .count();
            // Write a temporary file, then rename it, so a crash never leaves a half-written region.
            let tmp = path.with_extension("mca.tmp");
            fs::write(&tmp, region.write().map_err(named)?)?;
            fs::rename(&tmp, &path)?;
        }
    }
    Ok(chunks)
}

fn main() -> ExitCode {
    let Some(dir) = env::args().nth(1) else {
        eprintln!("usage: region_rewrite <region folder>");
        return ExitCode::FAILURE;
    };
    match rewrite(&dir) {
        Ok(n) => {
            println!("rewrote {n} chunks in {dir}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("region_rewrite: {e}");
            ExitCode::FAILURE
        }
    }
}
