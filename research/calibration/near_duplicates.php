<?php
// Offline research only. Read PHP as tokens without loading the target project.
declare(strict_types=1);

function bodies(string $file): Generator
{
    $source = file_get_contents($file);
    if ($source === false) {
        throw new RuntimeException("Cannot read $file");
    }
    $tokens = array_values(array_filter(
        PhpToken::tokenize($source, TOKEN_PARSE),
        static fn (PhpToken $t) => !$t->is([T_WHITESPACE, T_COMMENT, T_DOC_COMMENT])
    ));
    foreach ($tokens as $i => $token) {
        if ($token->id !== T_FUNCTION) {
            continue;
        }
        $j = $i + 1;
        if ($tokens[$j]->text === '&') {
            ++$j;
        }
        $name = $tokens[$j];
        if ($name->id !== T_STRING || ($tokens[$j + 1]->text ?? '') !== '(') {
            continue;
        }
        // Exclude the signature and skip abstract declarations. A named body
        // includes all nested expressions. Anonymous functions are not roots.
        $depth = 0;
        for (++$j; ; ++$j) {
            $t = $tokens[$j];
            if ($depth === 0 && $t->is([ord(';'), ord('{')])) {
                break;
            }
            $depth += (int) $t->is(ord('(')) - (int) $t->is(ord(')'));
        }
        if ($t->is(';')) {
            continue;
        }
        $start = $j + 1;
        $depth = 1;
        while ($depth > 0) {
            $t = $tokens[++$j];
            $depth += (int) $t->is([ord('{'), T_CURLY_OPEN, T_DOLLAR_OPEN_CURLY_BRACES]) - (int) $t->is(ord('}'));
        }
        if ($j > $start) {
            yield [$name->text, $name->line, $t->line, array_slice($tokens, $start, $j - $start)];
        }
    }
}

function signatures(array $body): array
{
    $ids = [];
    $values = array_map(static fn ($t) => [$t->id, $t->text], $body);
    // Preserve repeated-use relationships separately for each token kind.
    // Numbered slots are integers, so they cannot equal literal token text.
    $result = ['exact' => serialize($values)];
    foreach ([
        'variables' => [T_VARIABLE],
        'literals' => [T_CONSTANT_ENCAPSED_STRING, T_LNUMBER, T_DNUMBER],
        'names' => [T_STRING],
    ] as $mode => $kinds) {
        foreach ($values as $i => [$kind, $text]) {
            if (!in_array($kind, $kinds, true) || $text === '$this') {
                continue;
            }
            $ids[$kind] ??= [];
            $values[$i][1] = $ids[$kind][$text] ??= count($ids[$kind]);
        }
        $result[$mode] = serialize($values);
    }
    return $result;
}

// Independent control for edits that change body length. For this small
// experiment compare unique raw bodies within equal boundary buckets.
function insertions(array $buckets, array $sites): Generator
{
    foreach ($buckets as $bucket) {
        foreach ($bucket as $a => $short) {
            foreach ($bucket as $b => $long) {
                $gap = count($long) - count($short);
                if ($gap <= 0) {
                    continue;
                }
                $i = 0;
                while (isset($short[$i]) && $short[$i] === $long[$i]) {
                    ++$i;
                }
                if (array_slice($short, $i) === array_slice($long, $i + $gap)) {
                    yield ['mode' => 'insertion', 'gap' => $gap, 'sites' => [$sites[$a], $sites[$b]]];
                }
            }
        }
    }
}

function scan(string $root, int $minimum): array
{
    $paths = [];
    $tree = new RecursiveIteratorIterator(new RecursiveCallbackFilterIterator(
        new RecursiveDirectoryIterator($root, FilesystemIterator::SKIP_DOTS),
        static fn ($f) => !$f->isLink()
            && (!$f->isDir() || !in_array($f->getFilename(), ['.git', 'vendor', 'node_modules'], true))
    ));
    foreach ($tree as $file) {
        $name = strtolower($file->getFilename());
        if ($file->isFile() && str_ends_with($name, '.php') && !str_ends_with($name, '.blade.php')) {
            $paths[] = $file->getPathname();
        }
    }
    sort($paths, SORT_STRING);
    $sites = $index = $boundaries = [];
    foreach ($paths as $path) {
        foreach (bodies($path) as [$name, $line, $end, $body]) {
            $size = count($body);
            if ($size < $minimum) {
                continue;
            }
            $id = count($sites);
            $sites[] = [
                'path' => substr($path, strlen($root) + 1),
                'name' => $name, 'line' => $line, 'end' => $end, 'tokens' => $size,
            ];
            // The first site in a bucket identifies that equivalence class.
            // Emit a broader group only if it merges distinct prior buckets.
            $previous = -1;
            foreach (signatures($body) as $mode => $key) {
                if ($mode === 'exact' && $size >= 16 && !isset($index[$mode][$key])) {
                    $raw = array_map(static fn ($t) => serialize([$t->id, $t->text]), $body);
                    $edge = serialize([array_slice($raw, 0, 8), array_slice($raw, -8)]);
                    $boundaries[$edge][$id] = $raw;
                }
                $index[$mode][$key] ??= ['id' => $id, 'variants' => [], 'members' => []];
                $index[$mode][$key]['variants'][$previous] = true;
                $index[$mode][$key]['members'][] = $id;
                $previous = $index[$mode][$key]['id'];
            }
        }
    }
    $groups = [];
    foreach ($index as $mode => $buckets) {
        foreach ($buckets as $bucket) {
            if ($mode === 'exact' || count($bucket['variants']) < 2) {
                continue;
            }
            $groups[] = ['mode' => $mode, 'sites' => array_map(static fn ($id) => $sites[$id], $bucket['members'])];
        }
    }
    foreach (insertions($boundaries, $sites) as $pair) {
        $groups[] = $pair;
    }
    return ['files' => count($paths), 'bodies' => count($sites), 'groups' => $groups];
}

if (realpath($_SERVER['SCRIPT_FILENAME']) === __FILE__) {
    $root = realpath($argv[1] ?? '');
    if ($argc !== 3 || !$root || !is_dir($root) || !ctype_digit($argv[2]) || (int) $argv[2] < 1) {
        fwrite(STDERR, "Usage: php near_duplicates.php DIRECTORY MINIMUM_TOKENS\n");
        exit(2);
    }
    echo json_encode(scan($root, (int) $argv[2]), JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES), "\n";
}
