//! Every English string the user can see, in one place (AGENTS.md hard rule).
//!
//! Panel labels, button labels, dialog titles and messages live here. Code elsewhere refers to
//! these constants instead of writing user-facing text inline.

pub const PANEL_ID: &str = "part-numbers";
pub const PANEL_TITLE: &str = "Records";

pub const BUTTON_REFRESH: &str = "Refresh";
pub const BUTTON_SET_UP: &str = "Set up registry";

pub const COLUMN_ITEM: &str = "Item";
pub const COLUMN_VALUE: &str = "Value";

pub const STATUS_REGISTRY: &str = "Registry";
pub const STATUS_NOT_SET_UP: &str = "Not set up";
pub const STATUS_READY: &str = "Ready";
pub const STATUS_READ_ONLY: &str = "Read-only (owned by another install)";
pub const STATUS_DISPLAY_NAME: &str = "Display name";
pub const STATUS_NOT_SET: &str = "Not set";

pub const ERROR_DISPLAY_NAME: &str = "enter a display name";
pub const ERROR_ALREADY_SET_UP: &str = "this registry is already set up here";
pub const ERROR_OWNED_ELSEWHERE: &str = "another install owns this registry; use Take over registry";

// Shared registry (§6.5): the owner gives other installs their own share to write.
pub const STATUS_MEMBER: &str = "Member of a shared registry";
pub const ERROR_OWNER_ONLY: &str = "only the owner of the registry can do this";
pub const ERROR_CONFIRM_RETIRE: &str =
    "a retired member can never write again and its share is never reused; confirm to retire it";
pub const ERROR_MEMBER_NAME: &str = "enter the member's name";
pub const ERROR_MEMBER_INSTALL_ID: &str = "enter the install ID shown by Show install ID on the member's computer";
pub const ERROR_SLOT: &str = "enter the member's slot number";

// Members table on the Settings tab (§6.5, §9.1).
pub const TAB_MEMBERS: &str = "Members";
pub const BUTTON_RETIRE_MEMBER: &str = "Retire member";
pub const COLUMN_SLOT: &str = "Slot";
pub const COLUMN_SHARE: &str = "Share";
pub const COLUMN_USED: &str = "Used";
pub const MEMBER_OWNER: &str = "Owner";
pub const STATUS_WARNING: &str = "Warning";
pub const ERROR_PICK_MEMBER: &str = "pick a member in the Members table first";

/// "25%": a share or the part of it used.
pub fn percent(n: u64) -> String {
    format!("{n}%")
}

/// The status-table warning for a member close to the end of their share.
pub fn share_used_warning(name: &str, used: u64) -> String {
    format!("{name} has used {used}% of their share.")
}

/// The log line of Show install ID.
pub fn install_id_line(id: &str) -> String {
    format!("This computer's install ID: {id}")
}

// Default record types (§2.1). Written into a new registry's config; users may rename them.
pub const TYPE_PART: &str = "Part";
pub const TYPE_ASSEMBLY: &str = "Assembly";
pub const TYPE_DRAWING: &str = "Drawing";
pub const TYPE_PURCHASED: &str = "Purchased";
pub const TYPE_DOCUMENT: &str = "Document";

// The made-up "Meaningful" preset (§3.10): code list name and code descriptions.
pub const PRESET_AREA: &str = "Area";
pub const PRESET_MECHANICAL: &str = "Mechanical";
pub const PRESET_FASTENERS: &str = "Fasteners";
pub const PRESET_BRACKETS: &str = "Brackets";
pub const PRESET_SHAFTS: &str = "Shafts";
pub const PRESET_ELECTRICAL: &str = "Electrical";
pub const PRESET_CABLES: &str = "Cables";
pub const PRESET_CONNECTORS: &str = "Connectors";
pub const PRESET_MOTORS: &str = "Motors";
pub const PRESET_PACKAGING: &str = "Packaging";
pub const PRESET_BOXES: &str = "Boxes";
pub const PRESET_LABELS: &str = "Labels";

// Number decoding (§3.9): `MS321-000123` → "Electrical › Alternator · #123".
pub const EXPLAIN_SEPARATOR: &str = " · ";
pub const EXPLAIN_CODE_SEPARATOR: &str = " › ";

/// "#123": the running number in a decoded number.
pub fn explain_seq(n: &str) -> String {
    format!("#{n}")
}

/// "Project X": the project field in a decoded number.
pub fn explain_project(project: &str) -> String {
    format!("Project {project}")
}

// Stage 4: record and design entries (§5, §6.2, §6.4, §7).
pub const ERROR_NOT_SET_UP: &str = "set up the registry first";
pub const ERROR_REGISTRY_EMPTY: &str = "the registry folder is empty; connect the drive it is on";
pub const ERROR_CONFIRM_NEW_REGISTRY: &str =
    "this computer has used a registry before; connect its drive, or tick Start a new registry";
pub const ERROR_NO_DESIGN: &str = "open a design first";
pub const ERROR_NO_TARGET: &str = "this design has no number from the registry; enter a part number";
pub const ERROR_ALREADY_OWNER: &str = "this install already owns the registry";
pub const ERROR_CONFIRM_TAKE_OVER: &str =
    "taking over makes the other install read-only; confirm to take over this registry";
pub const ERROR_PURCHASED_ONLY: &str = "manufacturer, MPN and supplier are for purchased records only";
pub const ERROR_DOCUMENT_ONLY: &str = "a file reference is for document records only";
pub const ERROR_FILE_REF: &str = "enter a plain relative path inside the registry folder";
pub const ERROR_FILE_NAME: &str = "the file name template gives an empty name";
pub const ERROR_TEXT_FIELD: &str = "enter text, or leave it empty to clear the field";
pub const RELEASE_NOTE: &str = "Released";
pub const BULK_PROGRESS: &str = "Assigning numbers";

/// "{pn} is not in the registry": a number typed or found in a design that has no record.
pub fn unknown_number(pn: &str) -> String {
    format!("{pn} is not in the registry")
}

/// The warning logged when this install takes over a registry another install owned.
pub fn took_over(owner: &str) -> String {
    format!("took over the registry from install {owner}; that install is now read-only")
}

pub const CHECK_NO_NUMBER: &str = "This design has no part number";
pub const CHECK_DESIGN_FINE: &str = "This design matches the registry.";
pub const CHECK_NOT_LINKED: &str = "This design's part number is not linked to the registry; use Assign number";

pub fn check_unknown(pn: &str) -> String {
    format!("{pn} is not in the registry")
}

pub fn check_mismatch(design_pn: &str, registry_pn: &str) -> String {
    format!("The design says {design_pn}, but its registry record is {registry_pn}")
}

/// "Use B instead" (§5) for a superseded or obsolete part with active replacements.
pub fn check_use_instead(pn: &str, status: &str, replacements: &str) -> String {
    format!("{pn} is {status}. Use {replacements} instead")
}

pub fn check_status(pn: &str, status: &str) -> String {
    format!("{pn} is {status}")
}

pub fn check_revision(design: &str, registry: &str) -> String {
    format!("The design is at revision {design}, the registry at {registry}")
}

pub const STATUS_WORD_SUPERSEDED: &str = "superseded";
pub const STATUS_WORD_OBSOLETE: &str = "obsolete";
pub const STATUS_WORD_VOID: &str = "void";
pub const CHECK_NONE: &str = "no revision";
/// The Revision row's value when there is none.
pub const CHECK_NO_REVISION: &str = "No revision";

// What the Components tab says about one component.
pub const PART_NO_NUMBER: &str = "No part number";
pub const PART_NOT_LINKED: &str = "Not linked to the registry";

pub fn part_mismatch(registry_pn: &str) -> String {
    format!("Its registry record is {registry_pn}")
}

pub fn part_revision(registry: &str) -> String {
    format!("The registry is at revision {registry}")
}

pub fn parts_more(n: usize) -> String {
    format!("{n} more")
}

// Stage 6: CSV import and export (§10).
pub const ERROR_IMPORT_MISSING: &str = "put the file to import in the registry folder as import.csv";
pub const ERROR_CSV_TOO_LARGE: &str = "the file is larger than 1 MiB";
pub const ERROR_CSV_STATUS: &str = "status must be active, obsolete or void";
pub const ERROR_BOM_REPLY: &str = "the bill of materials could not be read";
pub const IMPORT_NOTE: &str = "Imported from CSV";
pub const PROGRESS_IMPORT_CHECK: &str = "Checking rows";
pub const PROGRESS_IMPORT_SAVE: &str = "Saving records";
pub const PROGRESS_EXPORT: &str = "Writing records";
pub const BOM_ITEM: &str = "Item";
pub const BOM_PART_NUMBER: &str = "Part number";
pub const BOM_DESCRIPTION: &str = "Description";
pub const BOM_REVISION: &str = "Revision";
pub const BOM_QUANTITY: &str = "Quantity";
pub const BOM_SUPERSEDED_BY: &str = "Superseded by";
pub const BOM_OBSOLETE: &str = "Obsolete";
pub const BOM_VOID: &str = "Void";
pub const ERROR_EXPORT_ROW_TOO_LARGE: &str = "a row is larger than 1 MiB";
pub const ERROR_EXPORT_TOO_MANY_FILES: &str = "the export needs more than 1000 files";

/// "project ACME does not match ME in the number": the project column disagrees with the number.
pub fn import_project_mismatch(column: &str, number: &str) -> String {
    format!("project {column} does not match {number} in the number")
}

/// "PRT-00001 is also on row 3": a number used twice in one import file.
pub fn import_repeated(pn: &str, row: usize) -> String {
    format!("{pn} is also on row {row}")
}

// Likely duplicates (§7.2, §7.3): Assign and Assign all ask before a number for a known part.
/// "PRT-00003 ACME mounting bracket looks similar; tick Assign anyway".
pub fn similar_record(pn: &str, description: &str) -> String {
    format!("{pn} {description} looks similar; tick Assign anyway")
}

/// "Bracket (PRT-00003)": one component in the Assign all list.
pub fn similar_component(description: &str, pn: &str) -> String {
    format!("{description} ({pn})")
}

/// The Assign all refusal: every component that looks like an existing record, in one line.
pub fn similar_components(list: &str) -> String {
    format!("these look like existing records: {list}; tick Assign anyway")
}

impl core::fmt::Display for crate::error::Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        use crate::error::Error as E;
        match self {
            E::SchemeName(n) => write!(
                f,
                "scheme name {n:?} is not allowed (up to 40 characters, no / and no spaces at the ends)"
            ),
            E::SchemeEmpty => f.write_str("a scheme needs at least one segment"),
            E::SchemeTooLong => f.write_str("this scheme has too many segments or makes numbers that are too long"),
            E::SchemeNotUnique => f.write_str("this scheme cannot keep numbers unique: add a running number"),
            E::SchemeTwoSequences => f.write_str("a scheme can have only one running number"),
            E::SequenceDigits(d) => write!(f, "a running number needs 1 to 12 digits, not {d}"),
            E::FixedText(t) => write!(f, "fixed text {t:?} must be 1 to 16 visible characters, with no spaces"),
            E::CheckNotLast => f.write_str("the check digit must be the last segment"),
            E::CheckWithoutDigits => f.write_str("a check digit needs digits to check"),
            E::SubCodeWithoutParent => f.write_str("a sub-code must follow a code list"),
            E::UnknownCodeList(n) => write!(f, "there is no code list named {n:?}"),
            E::FreeLength => f.write_str("the free-entry length is not valid"),
            E::RegexTooLong => f.write_str("the pattern is too long"),
            E::Regex(e) => write!(f, "the pattern is not valid: {e}"),
            E::UnknownScheme(n, v) => write!(f, "there is no scheme {n:?} version {v}"),
            E::SchemeVersion { name, expected } => {
                write!(
                    f,
                    "scheme {name:?} was changed elsewhere; reload it (expected version {expected})"
                )
            }
            E::TooManySchemes => f.write_str("a registry can hold at most 256 scheme versions and code lists"),
            E::CodeValue(v) => write!(f, "code {v:?} may only use A–Z and 0–9 (up to 8 characters)"),
            E::CodeDescription(v) => write!(f, "code {v:?} needs a description of up to 200 characters"),
            E::DuplicateCode(v) => write!(f, "code {v:?} is listed twice"),
            E::CodesTooDeep => f.write_str("code lists can nest only 8 levels deep"),
            E::TooManyCodes => f.write_str("this code list has too many codes"),
            E::CodeRemoved(v) => write!(f, "code {v:?} cannot be removed; retire it instead"),
            E::TypeName(k) => write!(f, "type {k:?} needs a name of 1 to 40 characters"),
            E::TypeKey(k) => write!(f, "type key {k:?} may only use a–z, 0–9 and _"),
            E::TypePrefix(p) => write!(f, "type prefix {p:?} may only use A–Z and 0–9 (up to 8 characters)"),
            E::DuplicateType(k) => write!(f, "type {k:?} has the same key or prefix as another type"),
            E::UnknownType(k) => write!(f, "there is no record type {k:?}"),
            E::TypeDisabled(k) => write!(f, "record type {k:?} is turned off"),
            E::TooManyTypes => f.write_str("a registry can have at most 64 record types"),
            E::MissingCode => f.write_str("pick a code"),
            E::UnknownCode(v) => write!(f, "{v:?} is not in the code list"),
            E::RetiredCode(v) => write!(f, "code {v:?} is retired"),
            E::NoChildCodes(v) => write!(f, "code {v:?} has no sub-codes to pick from"),
            E::MissingFree => f.write_str("fill in the free-entry part"),
            E::FreeRejected(t) => write!(f, "{t:?} does not match the free-entry rule"),
            E::MissingProject => f.write_str("this scheme needs a project"),
            E::Project(p) => write!(f, "project {p:?} may only use A–Z and 0–9 (up to 8 characters)"),
            E::ClockUnavailable => f.write_str("this scheme needs the date, but the clock is not available"),
            E::CounterExhausted(d) => write!(
                f,
                "every {d}-digit running number is used; add digits in a new scheme version"
            ),
            E::NoMatch(n) => write!(f, "{n:?} does not fit the scheme"),
            E::Ambiguous(n) => write!(f, "{n:?} can be read more than one way in this scheme"),
            E::CheckDigit(n) => write!(f, "the check digit of {n:?} is wrong"),
            E::NumberTooComplex => f.write_str("this number takes too long to check against the scheme"),
            E::Segments => f.write_str("the stored number does not match its scheme"),
            E::RevisionsOff => f.write_str("revisions are turned off for this type"),
            E::Revision(l) => write!(f, "{l:?} is not a revision this plugin can continue from"),
            E::NothingToRelease => f.write_str("there is no draft to release"),
            E::SkipList => f.write_str("the skipped letters must be A–Z and leave at least two letters"),
            E::RecordMissing(id) => write!(f, "record {id} is missing from the registry"),
            E::NotActive(pn) => write!(f, "{pn} is not active"),
            E::SelfLink(pn) => write!(f, "{pn} cannot replace itself"),
            E::ManyToMany => f.write_str("replace one part with many, or many with one, not many with many"),
            E::NoTargets => f.write_str("pick the old and the new parts"),
            E::Loop(pn) => write!(f, "this would make {pn} replace itself through a chain"),
            E::ChainTooLong => f.write_str("the replacement chain is too long to follow"),
            E::AlreadyVoid(pn) => write!(f, "{pn} is already void"),
            E::HasLinks(pn) => write!(f, "{pn} has replacement links; mark it obsolete instead"),
            E::LinksOutOfSync(pn) => write!(f, "the replacement links of {pn} do not match the other record"),
            E::TextTooLong => f.write_str("the text is longer than 1000 characters"),
            E::ReasonRequired => f.write_str("enter a reason"),
            E::BadFile { file, reason } => write!(f, "registry file {file} cannot be read: {reason}"),
            E::NewerFile { file, version } => write!(
                f,
                "registry file {file} was written by a newer version of this plugin (format {version}); update the plugin"
            ),
            E::FileTooLarge(file) => write!(f, "registry file {file} is larger than 1 MiB"),
            E::RegistryFull => f.write_str("the registry is full (one million records)"),
            E::DuplicateNumber(pn) => write!(f, "{pn} is already in the registry"),
            E::Storage(e) => write!(f, "the registry folder could not be used: {e}"),
            // Stage 3
            E::RecordTooLarge(pn) => write!(f, "{pn} is larger than 64 KiB and cannot be saved"),
            E::ShardFull(file) => write!(
                f,
                "registry file {file} would be larger than 1 MiB, so the change was not saved"
            ),
            E::SharedLayout(reason) => write!(f, "the shared-registry settings cannot be read: {reason}"),
            E::SharedChange => f.write_str("a member's share cannot be moved, shrunk or given to someone else"),
            E::AlreadyShared => f.write_str("the registry is already shared"),
            E::NotShared => f.write_str("share the registry first"),
            E::ShareSize(p) => write!(f, "a share must be a whole percent from 1 to 99, not {p}"),
            E::PastOwnerShare => f.write_str(
                "the registry already uses ids or running numbers past that share; give the owner a larger share",
            ),
            E::NoRoom => f.write_str("there is not enough room left for that share; pick a smaller one"),
            E::MemberExists(id) => write!(f, "install {id} already writes to this registry"),
            E::UnknownMember(slot) => write!(f, "there is no active member in slot {slot}"),
            E::OtherSlot(pn) => write!(
                f,
                "{pn} was issued by another member of the shared registry; ask them to change it"
            ),
            E::NotWriter => f.write_str("this computer cannot write to the registry"),
            E::SharedNeedsSeq => {
                f.write_str("a shared registry issues only numbers with a running number; this scheme has none")
            }
            E::InMemberRange(pn) => write!(f, "{pn} falls in a member's share of the shared registry"),
            E::MemberTyped => f.write_str(
                "members of a shared registry take numbers from the counter; ask the owner to enter or import this one",
            ),
        }
    }
}

// Stage 6: CSV file errors (§10).
impl core::fmt::Display for crate::csv::CsvError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        use crate::csv::CsvError as E;
        match self {
            E::NotUtf8 => f.write_str("the file is not UTF-8 text"),
            E::Empty => f.write_str("the file has no header row"),
            E::UnclosedQuote { row } => write!(f, "the quoted cell starting on row {row} never ends"),
            E::DuplicateColumn(c) => write!(f, "the header has column {c:?} twice"),
            E::MissingColumn(c) => write!(f, "the header needs a {c:?} column"),
        }
    }
}

// Stage 5
pub const TAB_REGISTRY: &str = "Registry";
pub const TAB_THIS_DESIGN: &str = "This design";
pub const TAB_SETTINGS: &str = "Settings";
pub const BUTTON_CHECK_DESIGN: &str = "Check design";
/// This design sub-tabs.
pub const TAB_DESIGN: &str = "Design";
pub const TAB_COMPONENTS: &str = "Components";
/// Registry sub-tabs.
pub const TAB_RESULTS: &str = "Results";
pub const TAB_FILTER: &str = "Filter";
pub const TAB_RECORD: &str = "Record";
pub const TAB_HISTORY: &str = "History";
/// Settings sub-tabs.
pub const TAB_TYPES: &str = "Types";
pub const TAB_CODES: &str = "Codes";
pub const TAB_OTHER: &str = "Other";
/// Marks the active row of a filter list.
pub const FILTER_MARK: &str = "\u{2713}";

/// Form labels start with two em spaces so their text lines up with the table cards below them,
/// which the host draws inset from the panel edge. The host trims plain leading spaces.
pub const FIELD_SEARCH: &str = "\u{2003}\u{2003}Search";
pub const FIELD_TYPE: &str = "Type";
pub const FIELD_STATUS: &str = "Status";
pub const FIELD_PROJECT: &str = "Project";
pub const FIELD_DISPLAY_NAME: &str = "\u{2003}\u{2003}Your name";
pub const FIELD_NUMBER: &str = "\u{2003}\u{2003}Number";

pub const COLUMN_NUMBER: &str = "Number";
pub const COLUMN_TYPE: &str = "Type";
pub const COLUMN_REVISION: &str = "Rev";
pub const COLUMN_STATUS: &str = "Status";
pub const COLUMN_DESCRIPTION: &str = "Description";
pub const COLUMN_DATE: &str = "Date";
pub const COLUMN_ACTION: &str = "Action";
pub const COLUMN_BY: &str = "By";
pub const COLUMN_NOTE: &str = "Note";
pub const COLUMN_NAME: &str = "Name";
pub const COLUMN_PREFIX: &str = "Prefix";
pub const COLUMN_SCHEME: &str = "Scheme";
pub const COLUMN_ENABLED: &str = "On";
pub const COLUMN_CODE: &str = "Code";
pub const COLUMN_PATTERN: &str = "Pattern";
pub const COLUMN_SEGMENT: &str = "Segment";
pub const COLUMN_TEXT: &str = "Text";

/// Status filter choices, in the order the panel shows them; the first means no filter.
pub const STATUS_ANY: &str = "Any";
pub const STATUS_ACTIVE: &str = "Active";
pub const STATUS_SUPERSEDED: &str = "Superseded";
pub const STATUS_OBSOLETE: &str = "Obsolete";
pub const STATUS_VOID: &str = "Void";
pub const STATUS_CHOICES: &[&str] = &[
    STATUS_ANY,
    STATUS_ACTIVE,
    STATUS_SUPERSEDED,
    STATUS_OBSOLETE,
    STATUS_VOID,
];
pub const STATUS_RETIRED: &str = "Retired";
/// The picked member's status after a first Retire member press.
pub const STATUS_CONFIRM_RETIRE: &str = "Press Retire member again";
pub const STATUS_OFFLINE: &str = "Offline: cached copy, read-only";
pub const STATUS_UNREACHABLE: &str = "Registry unreachable";
pub const STATUS_RESULTS: &str = "Results";
pub const STATUS_INSTALL_ID: &str = "Install ID";
pub const YES: &str = "Yes";
pub const NO: &str = "No";

pub const DESIGN_WARNING: &str = "Warning";
pub const DESIGN_RESULT: &str = "Result";
pub const DESIGN_OK: &str = "No problems found";
pub const DESIGN_NONE_OPEN: &str = "No design open";
pub const COLUMN_COMPONENT: &str = "Component";
pub const COLUMN_RESULT: &str = "Result";

pub const DETAIL_PROJECT: &str = "Project";
pub const DETAIL_MANUFACTURER: &str = "Manufacturer";
pub const DETAIL_MPN: &str = "Manufacturer part number";
pub const DETAIL_SUPPLIER: &str = "Supplier";
pub const DETAIL_FILE: &str = "File";
pub const DETAIL_SCHEME: &str = "Scheme";
pub const DETAIL_MEANING: &str = "Meaning";
pub const DETAIL_CACHED: &str = "Offline: only the cached summary is shown";

pub const SEGMENT_FIXED: &str = "Fixed text";
pub const SEGMENT_SUB_CODE: &str = "Sub-code";
pub const SEGMENT_SEQ: &str = "Running number";
pub const SEGMENT_YEAR: &str = "Year";
pub const SEGMENT_FREE: &str = "Free entry";
pub const SEGMENT_CHECK: &str = "Check digit";

pub const SHOP_SKIP_LETTERS: &str = "Revision letters skipped";
pub const SHOP_TEMPLATE: &str = "File-name template";
pub const SHOP_NONE: &str = "None";

pub const ACTION_ISSUED: &str = "Issued";
pub const ACTION_EDITED: &str = "Edited";
pub const ACTION_REVISED: &str = "Revised";
pub const ACTION_RELEASED: &str = "Released";
pub const ACTION_SUPERSEDED: &str = "Superseded";
pub const ACTION_SUPERSEDES: &str = "Supersedes";
pub const ACTION_OBSOLETED: &str = "Obsoleted";
pub const ACTION_VOIDED: &str = "Voided";

pub const ERROR_NO_RECORD: &str = "no such record";
pub const ERROR_OFFLINE: &str = "the registry folder cannot be reached, so shop settings cannot be changed";
pub const ERROR_NOTHING_TO_CHANGE: &str = "nothing to change";
pub const ERROR_UNKNOWN_STATUS: &str = "status must be Any, Active, Superseded, Obsolete or Void";
pub const ERROR_NEW_TYPE: &str = "a new type needs a name and a prefix";
pub const ERROR_NO_PARENT: &str = "there is no such code to put this under";
pub const ERROR_CODE_STATUS: &str = "code status must be active or retired";
pub const ERROR_COUNTER: &str = "counter must be shared or per_code";
pub const ERROR_DIGITS: &str = "this scheme has no running number";
pub const ERROR_UNKNOWN_SCHEME: &str = "there is no scheme with this name";

pub const PATTERN_SEQ_DIGIT: char = '#';
pub const PATTERN_SUB_CODE: &str = "<sub-code>";
pub const PATTERN_TYPE: &str = "<type>";
pub const PATTERN_PROJECT: &str = "<project>";
pub const PATTERN_YEAR: &str = "YYYY";
pub const PATTERN_FREE: &str = "<free>";
pub const PATTERN_CHECK: &str = "<check>";
pub const PATTERN_PER_CODE: &str = " (counter per code)";

/// `<Discipline>`: a code-list segment in a scheme pattern.
pub fn pattern_code(list: &str) -> String {
    format!("<{list}>")
}

/// A nested row in the code-list and replacement-chain tables, which have no tree view.
pub fn indented(depth: usize, text: &str) -> String {
    if depth == 0 {
        text.into()
    } else {
        format!("{}↳ {text}", "\u{2003}".repeat(depth - 1))
    }
}

/// A filter pick-list row: the active option is ticked, the others keep the same indent.
pub fn filter_option(active: bool, name: &str) -> String {
    if active {
        format!("{FILTER_MARK} {name}")
    } else {
        format!("\u{2003} {name}")
    }
}

/// "Simple v1": a scheme version in the settings table.
pub fn scheme_version(name: &str, version: u32) -> String {
    format!("{name} v{version}")
}

/// The results count line, with a hint when the list was cut short.
pub fn results_count(n: usize, more: bool) -> String {
    if more {
        format!("{n} shown; narrow the search to see the rest")
    } else {
        format!("{n} found")
    }
}

// Fix from registry (§9.3): writes the registry's values back into the design.
pub const BUTTON_FIX_FROM_REGISTRY: &str = "Fix from registry";
pub const DESIGN_FIXED: &str = "Fixed";
/// Numbers named in the fix summary before the rest become a count.
pub const FIX_MAX_NAMED: usize = 3;

pub fn fix_no_replacement(pn: &str, status: &str) -> String {
    format!("{pn} is {status} and has no replacement")
}

pub fn fix_several_replacements(pn: &str, status: &str) -> String {
    format!("{pn} is {status} and has more than one replacement")
}

/// "Fixed 3 parts. PRT-00007 is void and has no replacement."
pub fn fix_summary(fixed: usize, problems: &[String]) -> String {
    let mut out = match fixed {
        0 => "Nothing to fix.".to_owned(),
        1 => "Fixed 1 part.".to_owned(),
        n => format!("Fixed {n} parts."),
    };
    for p in problems.iter().take(FIX_MAX_NAMED) {
        out.push_str(&format!(" {p}."));
    }
    if problems.len() > FIX_MAX_NAMED {
        out.push_str(&format!(" {} more not fixed.", problems.len() - FIX_MAX_NAMED));
    }
    out
}

// Check registry (§9.2): a read-only scan of every slot's files.
pub const BUTTON_CHECK_REGISTRY: &str = "Check registry";
pub const CHECK_FINE: &str = "Registry looks fine.";
pub const COLUMN_LAST_CHECK: &str = "Last check";
pub const CHECK_TOO_LARGE: &str = "larger than 1 MiB";
pub const ERROR_CHECK_OFFLINE: &str = "the registry folder cannot be reached, so it cannot be checked";
pub const CHECK_INCOMPLETE: &str = "Registry too large to check at once; some files were not read.";

/// The first line when every record was read but some index files were not.
pub fn check_index_partial(n: usize) -> String {
    format!("Index only partly checked; {n} index files not read.")
}

/// A registry file the check could not read.
pub fn check_bad_file(file: &str, reason: &str) -> String {
    format!("{file}: cannot be read ({reason})")
}

/// Why a file from a newer plugin cannot be read.
pub fn check_newer_file(version: u64) -> String {
    format!("written by a newer version of this plugin (format {version})")
}

pub fn check_duplicate_number(pn: &str) -> String {
    format!("{pn}: number used by more than one record")
}

pub fn check_duplicate_id(id: u64) -> String {
    format!("record {id}: stored more than once")
}

pub fn check_outside_share(pn: &str) -> String {
    format!("{pn}: outside its share")
}

pub fn check_counter_behind(file: &str, pn: &str) -> String {
    format!("{file}: counter is behind {pn}")
}

pub fn check_missing_link(pn: &str, id: u64) -> String {
    format!("{pn}: links to record {id}, which does not exist")
}

pub fn check_loop(pn: &str) -> String {
    format!("{pn}: replacement chain loops")
}

pub fn check_index_without_record(file: &str, pn: &str) -> String {
    format!("{file}: {pn} has no record")
}

pub fn check_not_indexed(file: &str, pn: &str) -> String {
    format!("{pn}: missing from {file}")
}

/// The Last check table's final row when the report has more lines than the table shows. The
/// whole report goes to SolidCraft's Messages log.
pub fn check_table_more(more: usize) -> String {
    let lines = if more == 1 { "line" } else { "lines" };
    format!("{more} more {lines}; Help > Messages lists the full report.")
}

/// The last log line of a check that found problems: the status bar shows it after the run.
pub fn check_registry_summary(problems: usize) -> String {
    let word = if problems == 1 { "problem" } else { "problems" };
    format!("{problems} {word} in the registry; see Last check on the Settings tab.")
}

/// The last log line of Check design when the design does not match the registry.
pub fn check_design_summary(problems: usize) -> String {
    let word = if problems == 1 { "problem" } else { "problems" };
    format!("{problems} {word} with this design; see the This design tab.")
}

/// The last report line when the list was cut short.
pub fn check_more(shown: usize, total: usize) -> String {
    format!("Showing the first {shown} of {total} problems; fix these and check again for the rest.")
}
