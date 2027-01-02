<?php
// Only tokenize the supplied text. Never include a project file.
function namedRanges(string $source): array
{
    $tokens = array_values(array_filter(PhpToken::tokenize($source),
        static fn (PhpToken $t) => !$t->isIgnorable()));
    $stack = $ranges = [];
    $start = null;
    foreach ($tokens as $i => $token) {
        if ($token->id === T_FUNCTION) {
            $next = $i + 1;
            if (($tokens[$next]->text ?? '') === '&') {
                ++$next;
            }
            // Method names can be reserved words. Closures have no name.
            if (($tokens[$next]->text ?? '') !== '(' && ($tokens[$next + 1]->text ?? '') === '(') {
                $start = $token->pos;
            }
        } elseif (in_array($token->id, [ord('{'), T_CURLY_OPEN, T_DOLLAR_OPEN_CURLY_BRACES], true)) {
            $stack[] = $start;
            $start = null;
        } elseif ($token->id === ord(';')) {
            $start = null; // Abstract or interface declaration.
        } elseif ($token->id === ord('}')) {
            $open = array_pop($stack);
            if ($open !== null) {
                $ranges[] = [$open, $token->pos + 1];
            }
        }
    }
    return $ranges;
}

$paths = json_decode(stream_get_contents(STDIN), true, flags: JSON_THROW_ON_ERROR);
foreach ($paths as $path) {
    $source = file_get_contents($path);
    if ($source === false) {
        exit(1);
    }
    echo json_encode(namedRanges($source), JSON_THROW_ON_ERROR), "\n";
}
