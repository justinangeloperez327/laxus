//! `--features profile`: samples the whole process while one case runs and
//! prints the functions with the most inclusive and self samples.

use std::collections::{HashMap, HashSet};

pub struct Profiler(pprof::ProfilerGuard<'static>);

pub fn start() -> Profiler {
    Profiler(
        pprof::ProfilerGuardBuilder::default()
            .frequency(999)
            .blocklist(&["libc", "libgcc", "pthread", "vdso"])
            .build()
            .unwrap_or_else(|e| panic!("profiler: {e}")),
    )
}

fn short(name: &str) -> String {
    // Drop the trailing `::h0123abcd` hash.
    match name.rsplit_once("::h") {
        Some((head, tail)) if tail.len() == 16 => head.to_string(),
        _ => name.to_string(),
    }
}

impl Profiler {
    pub fn report(self, only_threads: &str, top: usize) {
        let report = self
            .0
            .report()
            .build()
            .unwrap_or_else(|e| panic!("report: {e}"));
        let mut inclusive: HashMap<String, usize> = HashMap::new();
        let mut own: HashMap<String, usize> = HashMap::new();
        let mut total = 0usize;
        for (frames, &count) in &report.data {
            let count = count.max(0) as usize;
            if !frames.thread_name.starts_with(only_threads) {
                continue;
            }
            let names: Vec<String> = frames
                .frames
                .iter()
                .flat_map(|f| f.iter().map(|s| short(&s.name())))
                .collect();
            // LAXUS_BENCH_FOCUS=<substring>: only stacks through a matching frame.
            if std::env::var("LAXUS_BENCH_FOCUS")
                .is_ok_and(|focus| !names.iter().any(|n| n.contains(&focus)))
            {
                continue;
            }
            total += count;
            if let Some(first) = names.first() {
                *own.entry(first.clone()).or_default() += count;
            }
            let unique: HashSet<&String> = names.iter().collect();
            for n in unique {
                *inclusive.entry(n.clone()).or_default() += count;
            }
        }
        for (title, map) in [("inclusive", inclusive), ("self", own)] {
            let mut v: Vec<_> = map.into_iter().collect();
            v.sort_by_key(|e| std::cmp::Reverse(e.1));
            println!("\n## {title} ({total} samples on `{only_threads}` threads)\n");
            for (name, n) in v.into_iter().take(top) {
                let name: String = name.chars().take(160).collect();
                println!("{:5.1}%  {name}", 100.0 * n as f64 / total.max(1) as f64);
            }
        }
    }
}
