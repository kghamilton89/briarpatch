<?php
namespace Example;

use Closure as Callback;

class Formatter {
    public function render($row) {
        $this->PREPARE();
        self::boot();
        array_map([$this, 'clean'], $row);
        $print = Callback::fromCallable(callback: [$this, 'printRow']);
        return [$this->label(...), $print];
    }

    // Used directly, as a callback, or as a first-class reference.
    private function prepare() {}
    private static function boot() {}
    private function clean($value) {}
    private function printRow() {}
    private function label() {}

    // Unused. Another class calls a method of the same name.
    private function discarded() {}
    private static function legacy() {}

    protected function extension() {}
    private function __clone() {}
}

class Other {
    public function run() { $this->discarded(); }
    private function discarded() {}
}

class Unresolved {
    public function run($name) { $this->$name(); }
    private function candidate() {}
}

class Stored {
    public function register($method) { return [$this, $method]; }
    private function handler() {}
}

class UnknownReceiver {
    public function run($object) { $object->save(); }
    private function save() {}
}

class Hooks {
    public function register() { return [$this, 'event']; }
    private function event() {}
    #[Listener]
    private function listener() {}
}

trait Delegates {
    public function run() { $this->delegate(); }
}
class Consumer {
    use Delegates;
    private function delegate() {}
}

class Coincidence {
    // Unused, but the unrelated literal makes this a known conservative miss.
    public function data() { return 'archive'; }
    private function archive() {}
}
