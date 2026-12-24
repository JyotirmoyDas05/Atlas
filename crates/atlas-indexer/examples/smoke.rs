//! Manual smoke test: `cargo run --release -p atlas-indexer --example smoke -- <query>`

use std::time::{Duration, Instant};

use atlas_indexer::{IndexConfig, search, start, status};

fn main() {
    let query = std::env::args().nth(1).unwrap_or_else(|| "cargo.toml".into());
    let data_dir = std::env::temp_dir().join("atlas-indexer-smoke");

    start(
        IndexConfig {
            data_dir,
            roots: Vec::new(),
            skip_dirs: Vec::new(),
        },
        None,
    );

    let started = Instant::now();
    loop {
        let st = status();
        println!("[{:>6.1}s] {:?}", started.elapsed().as_secs_f32(), st);
        if st.state == "ready" && st.source != "snapshot" {
            break;
        }
        if started.elapsed() > Duration::from_secs(300) {
            println!("timeout waiting for index");
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
    }

    for _ in 0..3 {
        let t = Instant::now();
        let hits = search(&query, 10);
        println!("search '{query}' took {:?} ({} hits)", t.elapsed(), hits.len());
        for h in hits {
            println!("  {} -> {}", h.title, h.path);
        }
    }
}
