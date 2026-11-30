//! CSV reading and writing for import and export (spec §10).
//!
//! RFC 4180: cells separated by commas, records by CRLF (LF alone is accepted on input), cells
//! with a comma, quote or line break quoted, quotes doubled. Files are UTF-8 without a byte
//! order mark; a leading mark on input (spreadsheets add one) is skipped.
//!
//! Exported cells that a spreadsheet would run as a formula (starting with `=`, `+`, `-`, `@`,
//! tab or carriage return) get a leading `'`. Import removes that `'` again, so an exported file
//! reads back unchanged.

/// Largest CSV file read or written in one piece: the host's file limit.
pub const MAX_CSV_BYTES: usize = 1024 * 1024;

const UTF8_BOM: &str = "\u{feff}";

/// Why a CSV file cannot be read. The message is its `Display` (in `strings.rs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CsvError {
    NotUtf8,
    /// No header row.
    Empty,
    /// A quoted cell that starts on this row (1 is the header) is never closed.
    UnclosedQuote {
        row: usize,
    },
    DuplicateColumn(String),
    MissingColumn(String),
}

/// One data row: its row number as a spreadsheet shows it (the header is row 1) and its cells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub number: usize,
    pub cells: Vec<String>,
}

impl Row {
    /// The cell at `column`, trimmed; empty when the row is short.
    pub fn get(&self, column: Option<usize>) -> &str {
        column
            .and_then(|c| self.cells.get(c))
            .map(|c| c.trim())
            .unwrap_or_default()
    }
}

/// A parsed file: header names and the non-blank data rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub header: Vec<String>,
    pub rows: Vec<Row>,
}

impl Table {
    /// The index of column `name`, ignoring case and surrounding spaces.
    pub fn column(&self, name: &str) -> Option<usize> {
        self.header.iter().position(|h| h.trim().eq_ignore_ascii_case(name))
    }

    /// Like [`Table::column`], for a column the file must have.
    pub fn require(&self, name: &str) -> Result<usize, CsvError> {
        self.column(name).ok_or_else(|| CsvError::MissingColumn(name.into()))
    }
}

/// Parses a CSV file. The first record is the header; header names must be unique (ignoring
/// case). Rows with only empty cells are skipped.
pub fn parse(bytes: &[u8]) -> Result<Table, CsvError> {
    let text = std::str::from_utf8(bytes).map_err(|_| CsvError::NotUtf8)?;
    let text = text.strip_prefix(UTF8_BOM).unwrap_or(text);
    let mut records = records(text)?.into_iter();
    let header = records.next().ok_or(CsvError::Empty)?;
    if header.iter().all(|h| h.trim().is_empty()) {
        return Err(CsvError::Empty);
    }
    for (i, name) in header.iter().enumerate() {
        let name = name.trim();
        let earlier = header.get(..i).unwrap_or_default();
        if !name.is_empty() && earlier.iter().any(|e| e.trim().eq_ignore_ascii_case(name)) {
            return Err(CsvError::DuplicateColumn(name.into()));
        }
    }
    let rows = records
        .enumerate()
        .filter(|(_, cells)| cells.iter().any(|c| !c.trim().is_empty()))
        .map(|(i, cells)| Row {
            number: i.saturating_add(2),
            cells: cells.into_iter().map(|c| unprotect(&c).to_owned()).collect(),
        })
        .collect();
    Ok(Table { header, rows })
}

/// Splits text into records of cells.
fn records(text: &str) -> Result<Vec<Vec<String>>, CsvError> {
    let mut out = Vec::new();
    let mut record = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut quote_row = 0;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    cell.push('"');
                }
                '"' => quoted = false,
                _ => cell.push(c),
            }
            continue;
        }
        match c {
            '"' if cell.is_empty() => {
                quoted = true;
                quote_row = out.len().saturating_add(1);
            }
            ',' => record.push(std::mem::take(&mut cell)),
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' | '\r' => {
                record.push(std::mem::take(&mut cell));
                out.push(std::mem::take(&mut record));
            }
            _ => cell.push(c),
        }
    }
    if quoted {
        return Err(CsvError::UnclosedQuote { row: quote_row });
    }
    if !cell.is_empty() || !record.is_empty() {
        record.push(cell);
        out.push(record);
    }
    Ok(out)
}

fn is_formula_start(c: char) -> bool {
    matches!(c, '=' | '+' | '-' | '@' | '\t' | '\r')
}

/// Removes the `'` that export puts before a formula-like cell.
fn unprotect(cell: &str) -> &str {
    match cell.strip_prefix('\'') {
        Some(rest) if rest.starts_with(is_formula_start) => rest,
        _ => cell,
    }
}

/// One cell as written: formula-like text gets a leading `'`, and a cell with a comma, quote
/// or line break is quoted.
pub fn cell(text: &str) -> String {
    let protected;
    let text = if text.starts_with(is_formula_start) {
        protected = format!("'{text}");
        protected.as_str()
    } else {
        text
    };
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

/// One record as written, ending in CRLF.
pub fn line<S: AsRef<str>>(cells: &[S]) -> String {
    let mut out = cells.iter().map(|c| cell(c.as_ref())).collect::<Vec<_>>().join(",");
    out.push_str("\r\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(t: &Table) -> Vec<Vec<&str>> {
        t.rows
            .iter()
            .map(|r| r.cells.iter().map(String::as_str).collect())
            .collect()
    }

    #[test]
    fn reads_rfc_4180() {
        let t = parse(b"part_number,description\r\nPRT-00001,\"ACME, bracket\"\r\nPRT-00002,\"say \"\"hi\"\"\"\r\n")
            .unwrap();
        assert_eq!(t.header, ["part_number", "description"]);
        assert_eq!(cells(&t), [["PRT-00001", "ACME, bracket"], ["PRT-00002", "say \"hi\""]]);
        assert_eq!(t.rows.iter().map(|r| r.number).collect::<Vec<_>>(), [2, 3]);
    }

    #[test]
    fn reads_lf_line_breaks_in_quotes_and_no_final_newline() {
        let t = parse(b"a,b\n\"two\nlines\",x\n,\n\nlast,").unwrap();
        assert_eq!(cells(&t), [vec!["two\nlines", "x"], vec!["last", ""]]);
        // Header 1, quoted row 2, blank rows 3 and 4 skipped, then row 5.
        assert_eq!(t.rows.iter().map(|r| r.number).collect::<Vec<_>>(), [2, 5]);
    }

    #[test]
    fn skips_a_leading_byte_order_mark() {
        let t = parse("\u{feff}Part_Number\r\nX\r\n".as_bytes()).unwrap();
        assert_eq!(t.column("part_number"), Some(0));
    }

    #[test]
    fn refuses_bad_files() {
        assert_eq!(parse(&[0xff, 0xfe]), Err(CsvError::NotUtf8));
        assert_eq!(parse(b""), Err(CsvError::Empty));
        assert_eq!(parse(b" , \r\n"), Err(CsvError::Empty));
        assert_eq!(parse(b"a\r\nx\r\n\"open"), Err(CsvError::UnclosedQuote { row: 3 }));
        assert_eq!(parse(b"Type,type\r\n"), Err(CsvError::DuplicateColumn("type".into())));
        let t = parse(b"a\r\n").unwrap();
        assert_eq!(t.require("b"), Err(CsvError::MissingColumn("b".into())));
    }

    #[test]
    fn short_rows_read_as_empty_cells() {
        let t = parse(b"a,b,c\r\n1\r\n").unwrap();
        let row = &t.rows[0];
        assert_eq!(row.get(t.column("a")), "1");
        assert_eq!(row.get(t.column("c")), "");
        assert_eq!(row.get(None), "");
    }

    #[test]
    fn writes_quoted_cells_with_crlf() {
        assert_eq!(
            line(&["PRT-00001", "a,b", "say \"hi\"", "two\nlines", ""]),
            "PRT-00001,\"a,b\",\"say \"\"hi\"\"\",\"two\nlines\",\r\n"
        );
    }

    #[test]
    fn protects_formula_cells() {
        for bad in ["=SUM(A1)", "+1", "-1", "@cmd", "\tx", "\rx"] {
            assert!(cell(bad).trim_start_matches('"').starts_with('\''), "{bad:?}");
        }
        assert_eq!(cell("=1,2"), "\"'=1,2\"");
        assert_eq!(cell("ACME"), "ACME");
        assert_eq!(cell("'quoted"), "'quoted");
    }

    #[test]
    fn round_trips() {
        let rows = [
            vec!["part_number", "description"],
            vec!["PRT-00001", "=HYPERLINK(\"x\")"],
            vec!["PRT-00002", "'kept as typed"],
            vec!["PRT-00003", "ACME, \"bracket\"\nsecond line"],
            vec!["PRT-00004", "-5 mm"],
        ];
        let text: String = rows.iter().map(|r| line(r)).collect();
        let t = parse(text.as_bytes()).unwrap();
        let back: Vec<Vec<&str>> = cells(&t);
        assert_eq!(back, rows[1..]);
    }
}
