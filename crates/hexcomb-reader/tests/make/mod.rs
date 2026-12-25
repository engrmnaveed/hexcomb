//! Makes files for tests, from nothing but made-up content.
use std::{
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

pub struct Temp(pub PathBuf);
impl Temp {
    pub fn new(name: &str) -> Temp {
        let d = std::env::temp_dir().join(format!("hexcomb-reader-{name}-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        Temp(d)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The cells of a sheet, one string per row with commas between them. A number, `=a formula`, `date:1.5`, `true:1` or text.
pub fn sheet(rows: &[(u32, &str)]) -> String {
    let mut out = String::new();
    for (n, cells) in rows {
        let _ = write!(out, "<row r=\"{n}\">");
        for (i, c) in cells.split(',').enumerate().filter(|c| !c.1.is_empty()) {
            let at = format!("{}{n}", (b'A' + i as u8) as char);
            let _ = match (c.strip_prefix('='), c.split_once(':').filter(|_| !c.starts_with('=')), c.parse::<f64>()) {
                (Some(f), ..) => write!(out, "<c r=\"{at}\"><f>{f}</f></c>"),
                (_, Some(("date", v)), _) => write!(out, "<c r=\"{at}\" s=\"1\"><v>{v}</v></c>"),
                (_, Some(("true", v)), _) => write!(out, "<c r=\"{at}\" t=\"b\"><v>{v}</v></c>"),
                (.., Ok(_)) => write!(out, "<c r=\"{at}\"><v>{c}</v></c>"),
                _ => write!(out, "<c r=\"{at}\" t=\"inlineStr\"><is><t>{c}</t></is></c>"),
            };
        }
        out += "</row>"
    }
    out
}

/// Writes an Excel file: the names of its sheets, what is in them, and whether they are hidden.
pub fn workbook(p: &Path, sheets: &[(&str, &str, bool)]) {
    const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    const LINKS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const PACK: &str = "http://schemas.openxmlformats.org/package/2006";
    let link = |id: usize, what: &str, to: &str| format!("<Relationship Id=\"r{id}\" Type=\"{LINKS}/{what}\" Target=\"{to}\"/>");
    let links = |all: String| format!("<Relationships xmlns=\"{PACK}/relationships\">{all}</Relationships>");
    let list: String = sheets
        .iter()
        .enumerate()
        .map(|(i, (n, _, hidden))| {
            let state = if *hidden { " state=\"hidden\"" } else { "" };
            format!("<sheet name=\"{n}\" sheetId=\"{0}\"{state} r:id=\"r{0}\"/>", i + 1)
        })
        .collect();
    let to_sheets: String = (1..=sheets.len()).map(|i| link(i, "worksheet", &format!("worksheets/sheet{i}.xml"))).collect();
    let styles = "<cellXfs count=\"2\"><xf numFmtId=\"0\"/><xf numFmtId=\"22\"/></cellXfs>";
    let mut files = vec![
        ("[Content_Types].xml".to_string(), format!("<Types xmlns=\"{PACK}/content-types\"/>")),
        ("_rels/.rels".into(), links(link(1, "officeDocument", "xl/workbook.xml"))),
        ("xl/workbook.xml".into(), format!("<workbook xmlns=\"{MAIN}\" xmlns:r=\"{LINKS}\"><sheets>{list}</sheets></workbook>")),
        ("xl/_rels/workbook.xml.rels".into(), links(to_sheets + &link(99, "styles", "styles.xml"))),
        ("xl/styles.xml".into(), format!("<styleSheet xmlns=\"{MAIN}\">{styles}</styleSheet>")),
    ];
    for (i, (_, rows, _)) in sheets.iter().enumerate() {
        let text = format!("<worksheet xmlns=\"{MAIN}\"><sheetData>{rows}</sheetData></worksheet>");
        files.push((format!("xl/worksheets/sheet{}.xml", i + 1), text))
    }
    fs::write(p, zip(&files)).unwrap()
}

/// A ZIP file whose files are only stored.
fn zip(files: &[(String, String)]) -> Vec<u8> {
    let le = |n: usize, len: usize| n.to_le_bytes()[..len].to_vec();
    let (mut out, mut list) = (vec![], vec![]);
    for (name, text) in files {
        let start = out.len();
        let sizes = [le(checksum(text.as_bytes()) as usize, 4), le(text.len(), 4), le(text.len(), 4), le(name.len(), 2), le(0, 2)].concat();
        let head = [le(20, 2), le(0, 8), sizes].concat();
        out.extend([b"PK\x03\x04".to_vec(), head.clone(), name.clone().into_bytes(), text.clone().into_bytes()].concat());
        list.extend([b"PK\x01\x02".to_vec(), le(20, 2), head, le(0, 6), le(0, 4), le(start, 4), name.clone().into_bytes()].concat())
    }
    let (at, n) = (out.len(), le(files.len(), 2));
    let end = [b"PK\x05\x06".to_vec(), le(0, 4), n.clone(), n, le(list.len(), 4), le(at, 4), le(0, 2)].concat();
    [out, list, end].concat()
}
fn checksum(b: &[u8]) -> u32 {
    let bit = |c: u32, _| if c & 1 == 1 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
    !b.iter().fold(!0u32, |c, x| (0..8).fold(c ^ *x as u32, bit))
}
