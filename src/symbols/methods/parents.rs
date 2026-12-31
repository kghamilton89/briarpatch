//! Native parents have no method indices. Only advisory review uses this
//! information, after looking up all project declarations and traits.

#[derive(Clone, Copy, PartialEq)]
pub enum UnindexedParent {
    Project(usize),
    StdClass,
    UserFilter,
    Exception,
    ErrorException,
    DateTime,
    DateTimeImmutable,
    DateTimeZone,
}

impl UnindexedParent {
    // Match the entire expanded name. A namespaced lookalike may supply
    // arbitrary methods, including magic call handlers.
    pub(super) fn classify(child: usize, name: &str) -> Self {
        if name.eq_ignore_ascii_case("stdClass") {
            Self::StdClass
        } else if name.eq_ignore_ascii_case("php_user_filter") {
            Self::UserFilter
        } else if name.eq_ignore_ascii_case("DateTime") {
            Self::DateTime
        } else if name.eq_ignore_ascii_case("DateTimeImmutable") {
            Self::DateTimeImmutable
        } else if name.eq_ignore_ascii_case("DateTimeZone") {
            Self::DateTimeZone
        } else if name.eq_ignore_ascii_case("ErrorException") {
            Self::ErrorException
        } else if EXCEPTIONS.iter().any(|ty| name.eq_ignore_ascii_case(ty)) {
            Self::Exception
        } else {
            Self::Project(child)
        }
    }

    pub(super) fn rules_out(self, method: &str) -> bool {
        let (shared, additional): (&[&str], &[&str]) = match self {
            Self::Project(_) => return false,
            Self::StdClass => return true,
            Self::UserFilter => (&["filter", "onCreate", "onClose"], &[]),
            Self::Exception => (EXCEPTION_METHODS, &[]),
            Self::ErrorException => (EXCEPTION_METHODS, &["getSeverity"]),
            Self::DateTime => (DATE_METHODS, &["createFromImmutable"]),
            Self::DateTimeImmutable => (DATE_METHODS, &["createFromMutable"]),
            Self::DateTimeZone => (ZONE_METHODS, &[]),
        };
        !shared
            .iter()
            .chain(additional)
            .any(|name| method.eq_ignore_ascii_case(name))
    }
}

// SPL exceptions inherit Exception's methods without adding any.
const EXCEPTIONS: &[&str] = &[
    "Exception",
    "LogicException",
    "BadFunctionCallException",
    "BadMethodCallException",
    "DomainException",
    "InvalidArgumentException",
    "LengthException",
    "OutOfRangeException",
    "RuntimeException",
    "OutOfBoundsException",
    "OverflowException",
    "RangeException",
    "UnderflowException",
    "UnexpectedValueException",
];

const EXCEPTION_METHODS: &[&str] = &[
    "__clone",
    "__construct",
    "__wakeup",
    "__toString",
    "getMessage",
    "getCode",
    "getFile",
    "getLine",
    "getTrace",
    "getPrevious",
    "getTraceAsString",
];

// Union across PHP 8.0–8.5 (php-src/ext/date/php_date.stub.php).
// Review has no target PHP version and never loads a local runtime.
const DATE_METHODS: &[&str] = &[
    "__construct",
    "__serialize",
    "__unserialize",
    "__wakeup",
    "__set_state",
    "add",
    "createFromFormat",
    "createFromInterface",
    "createFromTimestamp",
    "diff",
    "format",
    "getLastErrors",
    "getMicrosecond",
    "getOffset",
    "getTimestamp",
    "getTimezone",
    "modify",
    "setDate",
    "setISODate",
    "setMicrosecond",
    "setTime",
    "setTimestamp",
    "setTimezone",
    "sub",
];

const ZONE_METHODS: &[&str] = &[
    "__construct",
    "__serialize",
    "__unserialize",
    "__wakeup",
    "__set_state",
    "getLocation",
    "getName",
    "getOffset",
    "getTransitions",
    "listAbbreviations",
    "listIdentifiers",
];
