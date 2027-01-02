//! Read committed PHP as data, without checking out files or applying Git filters.
use super::{Analysis, Entry, Parser, has_extension, is_blade, parse_source};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    path::Path,
    process::{Command, Stdio},
};

fn git() -> Command {
    let mut command = Command::new("git");
    command.env("GIT_NO_LAZY_FETCH", "1");
    command
}

fn output(args: &[&str]) -> io::Result<Vec<u8>> {
    let result = git().args(args).output()?;
    if !result.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&result.stderr).trim().to_owned(),
        ));
    }
    Ok(result.stdout)
}

pub fn scan(
    base: &str,
    analysis: Analysis<'_>,
    exclude: &[String],
) -> io::Result<(String, Vec<Entry>)> {
    let commit = output(&[
        "rev-parse",
        "--verify",
        "--end-of-options",
        &format!("{base}^{{commit}}"),
    ])?;
    let commit = std::str::from_utf8(&commit)
        .map_err(io::Error::other)?
        .trim();
    if commit.is_empty() || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(io::Error::other("Invalid Git revision"));
    }
    let tree = output(&["ls-tree", "-rz", commit, "--", "."])?;
    let mut child = git()
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let entries = read_tree(
        &tree,
        exclude,
        Parser::new(analysis),
        child.stdin.take().unwrap(),
        BufReader::new(child.stdout.take().unwrap()),
    );
    let status = child.wait()?;
    let entries = entries?;
    if !status.success() {
        return Err(io::Error::other("Git failed to read base files"));
    }
    Ok((commit.into(), entries))
}

fn read_tree(
    tree: &[u8],
    exclude: &[String],
    mut parser: Parser<'_>,
    mut input: impl Write,
    mut output: impl BufRead,
) -> io::Result<Vec<Entry>> {
    let invalid = || io::Error::other("Incomplete Git tree or blob");
    let mut entries = Vec::new();
    for row in tree.split(|b| *b == 0).filter(|row| !row.is_empty()) {
        let tab = row.iter().position(|&b| b == b'\t').ok_or_else(invalid)?;
        let header = std::str::from_utf8(&row[..tab]).map_err(|_| invalid())?;
        let raw = &row[tab + 1..];
        // Git emits slash-separated bytes. Match before lossy display conversion
        // so an invalid byte never aliases a literal replacement character.
        if exclude.iter().any(|base| {
            raw.strip_prefix(base.as_bytes())
                .is_some_and(|tail| tail.is_empty() || tail.starts_with(b"/"))
        }) {
            continue;
        }
        let name = String::from_utf8_lossy(raw);
        // Match rule-specific paths against the original filename just as
        // in the working tree, even when its display form is lossy.
        #[cfg(unix)]
        let path = {
            use std::os::unix::ffi::OsStrExt;
            Path::new(std::ffi::OsStr::from_bytes(raw))
        };
        #[cfg(not(unix))]
        let path = Path::new(name.as_ref());
        if !header.starts_with("100")
            || !has_extension(path, "php")
            || is_blade(path)
            || path.starts_with(super::PHPSTAN_CACHE)
            || name
                .split('/')
                .any(|part| matches!(part, "vendor" | "node_modules" | ".git"))
        {
            continue;
        }
        let oid = header.split_whitespace().nth(2).ok_or_else(invalid)?;
        writeln!(input, "{oid}")?;
        input.flush()?;
        let mut response = String::new();
        output.read_line(&mut response)?;
        let size = response
            .trim_end()
            .strip_prefix(&format!("{oid} blob "))
            .ok_or_else(invalid)?
            .parse::<usize>()
            .map_err(io::Error::other)?;
        let mut data = Vec::new();
        output.by_ref().take(size as u64).read_to_end(&mut data)?;
        let mut end = [0];
        output.read_exact(&mut end)?;
        if data.len() != size || end[0] != b'\n' {
            return Err(invalid());
        }
        entries.push(Entry {
            path: path.into(),
            outcome: parse_source(&mut parser, &data, path),
        });
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unrelated_paths_do_not_require_utf8() {
        let tree = b"100644 blob abcd\tdata-\xff.txt\x00100644 blob ef12\tvendor/\xff.php\0";
        let result = read_tree(
            tree,
            &[],
            Parser::new(Analysis::Parse),
            Vec::new(),
            io::empty(),
        );
        assert!(result.unwrap().is_empty());
    }
}
