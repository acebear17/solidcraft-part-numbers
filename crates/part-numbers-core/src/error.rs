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

    // Registry files (§6.3)
    /// The file is not a registry file this version can read (the reason is for the log).
    BadFile {
        file: String,
        reason: String,
    },
    /// The file was written by a newer plugin version.
    NewerFile {
        file: String,
        version: u64,
    },
    FileTooLarge(String),
    RegistryFull,
    /// Another record already has this part number.
    DuplicateNumber(String),
    /// The host refused a registry read or write.
    Storage(String),
    /// The record (by part number) is over `registry::MAX_RECORD_BYTES` as JSON.
    RecordTooLarge(String),
    /// Saving would make this shard file larger than the host's limit; nothing was written.
    ShardFull(String),

    // Shared mode (§6.5)
    /// The `shared` section of `config.json` is not valid (the reason is for the log).
    SharedLayout(String),
    /// A settings change would move, shrink or reuse a member's share.
    SharedChange,
    /// The registry is already shared.
    AlreadyShared,
    /// The registry is not shared yet.
    NotShared,
    /// A share must be a whole percent from 1 to 99.
    ShareSize(u64),
    /// The registry already uses ids or numbers past the owner's share.
    PastOwnerShare,
    /// What is left of the ranges is smaller than the share asked for.
    NoRoom,
    /// The install ID is already a member, or is the owner.
    MemberExists(String),
    /// There is no active member in this slot.
    UnknownMember(u64),
    /// The record (by part number) is in another member's share.
    OtherSlot(String),
    /// This install cannot write to the registry.
    NotWriter,
    /// A number without a running number cannot be kept apart between writers.
    SharedNeedsSeq,
    /// The typed number falls in a member's share.
    InMemberRange(String),
    /// Members issue numbers only from the counter.
    MemberTyped,
}

impl Error {
    pub fn bad_file(file: &str, reason: impl ToString) -> Self {
        Self::BadFile {
            file: file.into(),
            reason: reason.to_string(),
        }
    }
}

impl std::error::Error for Error {}
