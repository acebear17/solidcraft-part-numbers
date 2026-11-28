//! The one error type of the core crate.
//!
//! The English text for each variant is in `strings.rs` (AGENTS.md: UI strings live there).

/// Result with the core [`Error`].
pub type Result<T> = core::result::Result<T, Error>;

/// Everything the core logic can refuse. Every variant carries enough to tell the user what to
/// change; the message is its `Display` (in `strings.rs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    // Schemes (§3)
    SchemeName(String),
    SchemeEmpty,
    SchemeTooLong,
    SchemeNotUnique,
    SchemeTwoSequences,
    SequenceDigits(u8),
    FixedText(String),
    CheckNotLast,
    CheckWithoutDigits,
    SubCodeWithoutParent,
    UnknownCodeList(String),
    FreeLength,
    RegexTooLong,
    Regex(String),
    UnknownScheme(String, u32),
    SchemeVersion {
        name: String,
        expected: u32,
    },
    TooManySchemes,

    // Code lists (§3.3, §3.7)
    CodeValue(String),
    CodeDescription(String),
    DuplicateCode(String),
    CodesTooDeep,
    TooManyCodes,
    CodeRemoved(String),

    // Record types (§2.1)
    TypeKey(String),
    /// The type (by key) has an empty or overlong name.
    TypeName(String),
    TypePrefix(String),
    DuplicateType(String),
    UnknownType(String),
    TypeDisabled(String),
    TooManyTypes,

    // Issuing and manual entry (§3.4, §3.5, §3.8)
    MissingCode,
    UnknownCode(String),
    RetiredCode(String),
    NoChildCodes(String),
    MissingFree,
    FreeRejected(String),
    MissingProject,
    Project(String),
    ClockUnavailable,
    CounterExhausted(u8),
    NoMatch(String),
    Ambiguous(String),
    CheckDigit(String),
    NumberTooComplex,
    Segments,

    // Revisions (§4)
    RevisionsOff,
    Revision(String),
    NothingToRelease,
    SkipList,

    // Supersession (§5)
    RecordMissing(u64),
    NotActive(String),
    SelfLink(String),
    ManyToMany,
    NoTargets,
    Loop(String),
    ChainTooLong,
    AlreadyVoid(String),
    HasLinks(String),
    LinksOutOfSync(String),
    TextTooLong,
    ReasonRequired,
}

impl std::error::Error for Error {}
