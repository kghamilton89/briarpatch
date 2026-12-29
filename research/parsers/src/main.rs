//! An isolated M1 experiment. Run in release mode, one parser per process.
mod cases;
mod parsers;

use std::{env, fs, path::PathBuf, time::Instant};

fn main() {
    let mut args = env::args().skip(1);
    let name = args.next().expect("expected mago, php-rs or tree-sitter");
    let Some(root) = args.next() else {
        cases::compare(parsers::parser(&name));
        return;
    };

    let start = Instant::now();
    let mut files = Vec::new();
    discover(root.into(), &mut files);
    files.sort();
    assert!(!files.is_empty(), "empty corpus");
    let discover_time = start.elapsed();

    let start = Instant::now();
    let sources: Vec<_> = files
        .iter()
        .map(|p| fs::read_to_string(p).unwrap())
        .collect();
    let read_time = start.elapsed();
    let bytes = sources.iter().map(String::len).sum::<usize>();
    println!(
        "{name}: {} files, {bytes} bytes, discover {discover_time:?}, read {read_time:?}",
        files.len()
    );

    let mut parse = parsers::parser(&name);
    let mut previous = None;
    for pass in 0..6 {
        let start = Instant::now();
        let failures: Vec<_> = sources
            .iter()
            .enumerate()
            .filter(|(_, source)| !parse(source, None))
            .map(|(index, _)| index)
            .collect();
        let elapsed = start.elapsed();
        println!("pass {pass}: {elapsed:?}, {} rejected", failures.len());
        if let Some(first) = &previous {
            assert_eq!(first, &failures, "diagnostics changed across passes");
        } else {
            for &index in &failures {
                eprintln!("diagnostic in {}", files[index].display());
            }
            previous = Some(failures);
        }
    }
}

fn discover(root: PathBuf, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(root).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        let path = entry.path();
        if kind.is_dir() {
            discover(path, files);
        } else if kind.is_file()
            && path.extension().is_some_and(|ext| ext == "php")
            && !path.to_string_lossy().ends_with(".blade.php")
        {
            files.push(path);
        }
    }
}
