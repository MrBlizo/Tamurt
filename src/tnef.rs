//! winmail.dat: the wrapper Outlook puts around an email's files and formatting when it thinks
//! that everybody uses Outlook (Microsoft's TNEF format). Tamurt opens it, so the person sees the
//! real files and text.

pub struct File {
    pub name: String,
    pub mime: String,
    pub cid: String,
    pub data: Vec<u8>,
}

#[derive(Default)]
pub struct Opened {
    pub files: Vec<File>,
    pub html: String,
    pub text: String,
}

pub fn is_wrapper(name: &str, mime: &str) -> bool {
    let m = mime.to_ascii_lowercase();
    name.eq_ignore_ascii_case("winmail.dat") || m == "application/ms-tnef" || m == "application/vnd.ms-tnef"
}

/// Reads numbers in a row; running past the end is an ordinary answer, the file comes from a stranger.
struct Cur<'a>(&'a [u8]);

impl<'a> Cur<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if n > self.0.len() {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

fn zeroless(b: &[u8]) -> &[u8] {
    b.iter().position(|c| *c == 0).map_or(b, |i| &b[..i])
}

pub(crate) fn page(n: u32) -> &'static encoding_rs::Encoding {
    use encoding_rs::*;
    match n {
        932 => SHIFT_JIS,
        936 => GBK,
        949 => EUC_KR,
        950 => BIG5,
        874 => WINDOWS_874,
        1250 => WINDOWS_1250,
        1251 => WINDOWS_1251,
        1253 => WINDOWS_1253,
        1254 => WINDOWS_1254,
        1255 => WINDOWS_1255,
        1256 => WINDOWS_1256,
        1257 => WINDOWS_1257,
        1258 => WINDOWS_1258,
        65001 => UTF_8,
        _ => WINDOWS_1252,
    }
}

fn utf16(b: &[u8]) -> String {
    let v: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    String::from_utf16_lossy(&v)
}

/// MAPI properties: (id, type, value). Only the first value of a list is kept.
fn props<'a>(data: &'a [u8]) -> Vec<(u16, u16, &'a [u8])> {
    let mut c = Cur(data);
    let mut out = vec![];
    let mut read = || -> Option<()> {
        for _ in 0..c.u32()?.min(20_000) {
            let (kind, id) = (c.u16()?, c.u16()?);
            if id >= 0x8000 {
                c.take(16)?;
                if c.u32()? == 0 {
                    c.u32()?;
                } else {
                    let n = c.u32()? as usize;
                    c.take(n)?;
                    c.take((4 - n % 4) % 4)?;
                }
            }
            let base = kind & 0x0fff;
            let sized = matches!(base, 0x1e | 0x1f | 0x102 | 0x0d);
            let many = kind & 0x1000 != 0 || sized;
            let n = if many { c.u32()? } else { 1 };
            for i in 0..n {
                let v = if sized {
                    let len = c.u32()? as usize;
                    let v = c.take(len)?;
                    c.take((4 - len % 4) % 4)?;
                    v
                } else {
                    c.take(match base { 0x05 | 0x06 | 0x07 | 0x14 | 0x40 => 8, 0x48 => 16, _ => 4 })?
                };
                if i == 0 {
                    out.push((id, base, v));
                }
            }
        }
        Some(())
    };
    read();
    out
}

pub fn open(data: &[u8]) -> Option<Opened> {
    open_deep(data, 0)
}

fn open_deep(data: &[u8], depth: u8) -> Option<Opened> {
    let mut c = Cur(data);
    if c.u32()? != 0x223E_9F78 || depth > 3 {
        return None;
    }
    c.u16()?;
    let mut out = Opened::default();
    let mut cp = 1252u32;
    let mut now: Option<File> = None;
    let mut inner = vec![];
    loop {
        // part of the message or of a file, which attribute, its bytes, a checksum
        let Some(_level) = c.u8() else { break };
        let (Some(id), Some(len)) = (c.u32(), c.u32()) else { break };
        let Some(v) = c.take(len as usize) else { break };
        if c.u16().is_none() && id & 0xffff != 0x9005 {
            break;
        }
        let words = |b: &[u8]| page(cp).decode(zeroless(b)).0.trim().to_string();
        match id & 0xffff {
            0x9007 => cp = Cur(v).u32().unwrap_or(1252),
            0x9002 => {
                out.files.extend(now.take());
                now = Some(File { name: String::new(), mime: String::new(), cid: String::new(), data: vec![] });
            }
            0x8010 => if let Some(f) = &mut now { if f.name.is_empty() { f.name = words(v) } },
            0x800f => if let Some(f) = &mut now { f.data = v.to_vec() },
            0x800c => out.text = page(cp).decode(zeroless(v)).0.into_owned(),
            0x9005 => {
                let Some(f) = &mut now else { continue };
                for (id, kind, v) in props(v) {
                    let text = || if kind == 0x1f { utf16(v) } else { words(v) };
                    match (id, kind) {
                        (0x3707, 0x1e | 0x1f) if !text().is_empty() => f.name = text(),
                        (0x3001, 0x1e | 0x1f) if f.name.is_empty() => f.name = text(),
                        (0x370e, 0x1e | 0x1f) => f.mime = text(),
                        (0x3712, 0x1e | 0x1f) => f.cid = text().trim_matches(['<', '>']).to_string(),
                        (0x3701, 0x102) if f.data.is_empty() => f.data = v.to_vec(),
                        // an email inside the email, wrapped the same way
                        (0x3701, 0x0d) if v.len() > 16 => match open_deep(&v[16..], depth + 1) {
                            Some(o) => inner.push(o),
                            None => f.data = v[16..].to_vec(),
                        },
                        _ => {}
                    }
                }
            }
            0x9003 => {
                let list = props(v);
                if let Some((_, _, n)) = list.iter().find(|p| p.0 == 0x3fde || p.0 == 0x3ffd) {
                    cp = Cur(n).u32().filter(|n| *n > 0).unwrap_or(cp);
                }
                for (id, kind, v) in list {
                    match id {
                        0x1013 if out.html.is_empty() => out.html = if kind == 0x1f { utf16(v) } else { page(cp).decode(zeroless(v)).0.into_owned() },
                        0x1000 if out.text.is_empty() => out.text = if kind == 0x1f { utf16(v) } else { page(cp).decode(zeroless(v)).0.into_owned() },
                        0x1009 => if let Some((html, text)) = unpack(v).map(|r| from_rtf(&r)) {
                            if out.html.is_empty() { out.html = html }
                            if out.text.is_empty() { out.text = text }
                        },
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    out.files.extend(now);
    out.files.retain(|f| !f.data.is_empty());
    for (n, f) in out.files.iter_mut().enumerate() {
        if f.name.is_empty() {
            f.name = format!("file {}", n + 1);
        }
        if f.mime.is_empty() || !f.mime.contains('/') {
            f.mime = mime_of(&f.name).into();
        }
    }
    for o in inner {
        out.files.extend(o.files);
        if out.text.trim().is_empty() && out.html.trim().is_empty() {
            (out.text, out.html) = (o.text, o.html);
        }
    }
    Some(out)
}

pub fn mime_of(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "txt" => "text/plain",
        "csv" => "text/csv",
        "ics" => "text/calendar",
        "zip" => "application/zip",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "application/octet-stream",
    }
}

/// Outlook's packed RTF (MS-OXRTFCP).
pub(crate) fn unpack(data: &[u8]) -> Option<Vec<u8>> {
    let mut c = Cur(data);
    let (_, raw, kind, _) = (c.u32()?, c.u32()? as usize, c.u32()?, c.u32()?);
    if kind == 0x414c_454d {
        return Some(c.0[..raw.min(c.0.len())].to_vec());
    }
    if kind != 0x7546_5a4c || raw > 80_000_000 {
        return None;
    }
    let start = b"{\\rtf1\\ansi\\mac\\deff0\\deftab720{\\fonttbl;}{\\f0\\fnil \\froman \\fswiss \\fmodern \\fscript \\fdecor MS Sans SerifSymbolArialTimes New RomanCourier{\\colortbl\\red0\\green0\\blue0\r\n\\par \\pard\\plain\\f0\\fs20\\b\\i\\u\\tab\\tx";
    let mut dict = [0u8; 4096];
    dict[..start.len()].copy_from_slice(start);
    let mut at = start.len();
    let mut out = Vec::with_capacity(raw);
    while out.len() < raw {
        let Some(flags) = c.u8() else { break };
        for bit in 0..8 {
            if flags & (1 << bit) == 0 {
                let Some(b) = c.u8() else { return Some(out) };
                out.push(b);
                dict[at] = b;
                at = (at + 1) & 4095;
            } else {
                let (Some(a), Some(b)) = (c.u8(), c.u8()) else { return Some(out) };
                let from = ((a as usize) << 4) | (b as usize >> 4);
                if from == at {
                    return Some(out);
                }
                for i in 0..(b as usize & 15) + 2 {
                    let ch = dict[(from + i) & 4095];
                    out.push(ch);
                    dict[at] = ch;
                    at = (at + 1) & 4095;
                }
            }
        }
    }
    Some(out)
}

/// The HTML that Outlook hid inside the RTF, or else the bare words: (html, text).
pub(crate) fn from_rtf(rtf: &[u8]) -> (String, String) {
    let head = String::from_utf8_lossy(&rtf[..rtf.len().min(400)]).into_owned();
    let is_html = head.contains("\\fromhtml");
    // for each open group: hidden words, formatting for RTF readers only, inside an HTML tag, bytes a \u stands for
    #[derive(Clone, Copy)]
    struct Group { skip: bool, rtf_only: bool, tag: bool, uc: usize }
    let mut stack = vec![Group { skip: false, rtf_only: false, tag: false, uc: 1 }];
    let (mut out, mut bytes): (String, Vec<u8>) = (String::new(), vec![]);
    let mut cp = 1252;
    let mut fonts: std::collections::HashMap<i32, u32> = Default::default();
    let (mut font_now, mut in_fonts) = (None::<i32>, 0usize);
    let (mut i, mut drop) = (0, 0usize);
    fn flush(bytes: &mut Vec<u8>, cp: u32, out: &mut String) {
        if !bytes.is_empty() {
            out.push_str(&page(cp).decode_without_bom_handling(bytes).0);
            bytes.clear();
        }
    }
    let (mut page_now, mut fresh) = (cp, false);
    while i < rtf.len() {
        let g = *stack.last().unwrap_or(&Group { skip: true, rtf_only: false, tag: false, uc: 1 });
        let shown = !g.skip && (!g.rtf_only || g.tag) && (is_html || !g.tag);
        match rtf[i] {
            b'{' => {
                stack.push(g);
                i += 1;
                fresh = true;
                continue;
            }
            b'}' => {
                flush(&mut bytes, page_now, &mut out);
                if stack.len() > 1 {
                    stack.pop();
                }
                if in_fonts > stack.len() {
                    in_fonts = 0;
                }
                i += 1;
            }
            b'\\' => {
                i += 1;
                let Some(&n) = rtf.get(i) else { break };
                if n == b'\'' {
                    let v = rtf.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
                    i += 3;
                    if drop > 0 { drop -= 1 } else if let (Some(v), true) = (v, shown) { bytes.push(v) }
                } else if n.is_ascii_alphabetic() {
                    let a = i;
                    while i < rtf.len() && rtf[i].is_ascii_alphabetic() { i += 1 }
                    let word = std::str::from_utf8(&rtf[a..i]).unwrap_or("");
                    let b = i;
                    if rtf.get(i) == Some(&b'-') { i += 1 }
                    while i < rtf.len() && rtf[i].is_ascii_digit() { i += 1 }
                    let num: Option<i32> = std::str::from_utf8(&rtf[b..i]).ok().and_then(|s| s.parse().ok());
                    if rtf.get(i) == Some(&b' ') { i += 1 }
                    let top = stack.len();
                    let Some(g) = stack.last_mut() else { break };
                    match word {
                        "ansicpg" => { cp = num.unwrap_or(1252) as u32; page_now = cp }
                        "fonttbl" => { g.skip = true; in_fonts = top }
                        "f" if in_fonts > 0 => font_now = num,
                        "fcharset" if in_fonts > 0 => if let (Some(f), Some(n)) = (font_now, num) {
                            let p = match n { 128 => 932, 129 => 949, 134 => 936, 136 => 950, 161 => 1253, 162 => 1254, 163 => 1258, 177 => 1255, 178 => 1256, 186 => 1257, 204 => 1251, 222 => 874, 238 => 1250, _ => 0 };
                            if p > 0 { fonts.insert(f, p); }
                        },
                        "f" => {
                            flush(&mut bytes, page_now, &mut out);
                            page_now = num.and_then(|n| fonts.get(&n)).copied().unwrap_or(cp);
                        }
                        "colortbl" | "stylesheet" | "info" | "pict" | "header" | "footer" | "listtable" | "generator" | "themedata" => g.skip = true,
                        "htmltag" => { g.tag = true; g.skip = false; g.rtf_only = false }
                        "mhtmltag" => g.skip = true,
                        "htmlrtf" => { flush(&mut bytes, page_now, &mut out); g.rtf_only = num != Some(0) }
                        "uc" => g.uc = num.unwrap_or(1).max(0) as usize,
                        "u" => {
                            flush(&mut bytes, page_now, &mut out);
                            let v = num.unwrap_or(0) as i16 as u16;
                            drop = g.uc;
                            if shown {
                                // the two halves of an emoji come one after the other
                                if (0xdc00..0xe000).contains(&v) && out.ends_with('\u{e000}') {
                                    out.pop();
                                } else if (0xd800..0xdc00).contains(&v) {
                                    let low = low_half(&rtf[i..]);
                                    if let Some(c) = low.and_then(|l| char::decode_utf16([v, l]).next()).and_then(|r| r.ok()) { out.push(c); out.push('\u{e000}') }
                                } else if let Some(c) = char::from_u32(v as u32) { out.push(c) }
                            }
                        }
                        "par" | "line" if shown => { flush(&mut bytes, page_now, &mut out); out.push_str("\r\n") }
                        "tab" if shown => bytes.push(b'\t'),
                        "lquote" if shown => { flush(&mut bytes, page_now, &mut out); out.push('‘') }
                        "rquote" if shown => { flush(&mut bytes, page_now, &mut out); out.push('’') }
                        "ldblquote" if shown => { flush(&mut bytes, page_now, &mut out); out.push('“') }
                        "rdblquote" if shown => { flush(&mut bytes, page_now, &mut out); out.push('”') }
                        "endash" if shown => { flush(&mut bytes, page_now, &mut out); out.push('–') }
                        "emdash" if shown => { flush(&mut bytes, page_now, &mut out); out.push('—') }
                        "bullet" if shown => { flush(&mut bytes, page_now, &mut out); out.push('•') }
                        "bin" => i = (i + num.unwrap_or(0).max(0) as usize).min(rtf.len()),
                        _ => {}
                    }
                } else {
                    i += 1;
                    match n {
                        // {\*\something: a reader that doesn't know it skips the group
                        b'*' if fresh => {
                            let rest = &rtf[i..];
                            if !(rest.starts_with(b"\\htmltag")) { if let Some(g) = stack.last_mut() { g.skip = true } }
                        }
                        b'\\' | b'{' | b'}' if shown => bytes.push(n),
                        b'~' if shown => { flush(&mut bytes, page_now, &mut out); out.push_str(if is_html { "&nbsp;" } else { "\u{a0}" }) }
                        b'_' if shown => bytes.push(b'-'),
                        b'\n' | b'\r' if shown => bytes.extend(b"\r\n"),
                        _ => {}
                    }
                }
            }
            b'\r' | b'\n' => i += 1,
            b => {
                i += 1;
                if drop > 0 { drop -= 1 } else if shown { bytes.push(b) }
            }
        }
        fresh = false;
    }
    flush(&mut bytes, page_now, &mut out);
    let out = out.replace('\u{e000}', "");
    if is_html { (out, String::new()) } else { (String::new(), out.trim().to_string()) }
}

fn low_half(rest: &[u8]) -> Option<u16> {
    let t = std::str::from_utf8(&rest[..rest.len().min(24)]).ok()?;
    let t = &t[t.find("\\u")? + 2..];
    let n: String = t.chars().take_while(|c| c.is_ascii_digit() || *c == '-').collect();
    Some(n.parse::<i32>().ok()? as i16 as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attr(level: u8, id: u32, v: &[u8]) -> Vec<u8> {
        let sum: u16 = v.iter().fold(0u16, |a, b| a.wrapping_add(*b as u16));
        [&[level][..], &id.to_le_bytes(), &(v.len() as u32).to_le_bytes(), v, &sum.to_le_bytes()].concat()
    }
    fn prop(id: u16, kind: u16, v: &[u8]) -> Vec<u8> {
        let mut o = [&kind.to_le_bytes()[..], &id.to_le_bytes(), &1u32.to_le_bytes(), &(v.len() as u32).to_le_bytes(), v].concat();
        while o.len() % 4 != 0 { o.push(0) }
        o
    }
    fn list(p: &[Vec<u8>]) -> Vec<u8> {
        [(p.len() as u32).to_le_bytes().to_vec(), p.concat()].concat()
    }
    fn wide(s: &str) -> Vec<u8> {
        s.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()).collect()
    }
    fn plain_rtf(rtf: &[u8]) -> Vec<u8> {
        [&(rtf.len() as u32 + 12).to_le_bytes()[..], &(rtf.len() as u32).to_le_bytes(), &0x414c_454du32.to_le_bytes(), &[0; 4], rtf].concat()
    }

    fn wrapper() -> Vec<u8> {
        let rtf = br"{\rtf1\ansi\ansicpg1252\fromhtml1 \deff0{\fonttbl{\f0\fswiss Arial;}{\f1\fcharset204 Arial;}}{\*\htmltag64 <p>}\htmlrtf \par\htmlrtf0 Caf\'e9 {\f1 \'cf\'f0} \u8364? {\*\htmltag84 <b>}\htmlrtf {\b\htmlrtf0 50 \{x\}\htmlrtf }\htmlrtf0{\*\htmltag92 </b>}{\*\mhtmltag64 <hidden>}{\*\htmltag72 </p>}}";
        [
            vec![0x78, 0x9f, 0x3e, 0x22, 1, 0],
            attr(1, 0x0006_9007, &[0xe4, 4, 0, 0, 0, 0, 0, 0]),
            attr(1, 0x0006_9003, &list(&[prop(0x1009, 0x102, &plain_rtf(rtf))])),
            attr(2, 0x0006_9002, &[0; 14]),
            attr(2, 0x0001_8010, b"SHORT~1.XLS\0"),
            attr(2, 0x0006_800f, b"sheet bytes"),
            attr(2, 0x0006_9005, &list(&[prop(0x3707, 0x1f, &wide("Résultats du stage.xlsx"))])),
            attr(2, 0x0006_9002, &[0; 14]),
            attr(2, 0x0006_9005, &list(&[prop(0x3707, 0x1e, b"logo.png\0"), prop(0x3712, 0x1e, b"logo@x\0"), prop(0x3701, 0x102, b"PNG")])),
        ]
        .concat()
    }

    #[test]
    fn files_and_words_come_out() {
        let o = open(&wrapper()).unwrap();
        let f: Vec<_> = o.files.iter().map(|f| (f.name.as_str(), f.mime.as_str(), f.cid.as_str(), f.data.as_slice())).collect();
        assert_eq!(f, vec![("Résultats du stage.xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "", &b"sheet bytes"[..]), ("logo.png", "image/png", "logo@x", &b"PNG"[..])]);
        assert_eq!(o.html, "<p>Café Пр € <b>50 {x}</b></p>");
    }

    #[test]
    fn the_whole_email_is_repaired() {
        use base64::Engine;
        let b = base64::engine::general_purpose::STANDARD.encode(wrapper());
        let raw = format!("From: a@x.org\r\nTo: b@x.org\r\nSubject: S\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=B\r\n\r\n--B\r\nContent-Type: text/plain\r\n\r\n\r\n--B\r\nContent-Type: application/ms-tnef; name=\"winmail.dat\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{b}\r\n--B--\r\n");
        let m = crate::net::parse_raw(raw.as_bytes(), 1, 1).unwrap();
        assert_eq!(m.attachments.iter().map(|a| a.0.as_str()).collect::<Vec<_>>(), ["Résultats du stage.xlsx", "logo.png"]);
        assert!(m.body_html.contains("Café"));
        assert_eq!(crate::net::content_ids(raw.as_bytes(), "a@x.org")[1].3, "logo@x");
    }

    #[test]
    fn packed_words_are_unpacked() {
        // the example in Microsoft's own description of the format
        let v = [0x2d, 0, 0, 0, 0x2b, 0, 0, 0, 0x4c, 0x5a, 0x46, 0x75, 0xf1, 0xc5, 0xc7, 0xa7, 0x03, 0, 0x0a, 0, 0x72, 0x63, 0x70, 0x67, 0x31, 0x32, 0x35, 0x42, 0x32, 0x0a, 0xf3, 0x20, 0x68, 0x65, 0x6c, 0x09, 0, 0x20, 0x62, 0x77, 0x05, 0xb0, 0x6c, 0x64, 0x7d, 0x0a, 0x80, 0x0f, 0xa0];
        assert_eq!(String::from_utf8(unpack(&v).unwrap()).unwrap(), "{\\rtf1\\ansi\\ansicpg1252\\pard hello world}\r\n");
        assert_eq!(from_rtf(&unpack(&v).unwrap()).1, "hello world");
    }

    #[test]
    fn damaged_ones_do_no_harm() {
        let good = wrapper();
        for i in 0..good.len() {
            let _ = open(&good[..i]);
            let mut b = good.clone();
            b[i] = b[i].wrapping_add(127);
            let _ = open(&b);
        }
        assert!(open(b"nothing").is_none());
    }

    /// Real files from Outlook, when they are there: TAMURT_TNEF=/folder cargo test --lib tnef
    #[test]
    fn real_ones() {
        let Ok(dir) = std::env::var("TAMURT_TNEF") else { return };
        for f in std::fs::read_dir(dir).unwrap().flatten().filter(|f| f.path().is_file()) {
            let o = open(&std::fs::read(f.path()).unwrap());
            println!("{:32} {}", f.file_name().to_string_lossy(), o.map(|o| format!("html {} text {} files {:?}", o.html.len(), o.text.len(), o.files.iter().map(|f| format!("{} {}", f.name, f.data.len())).collect::<Vec<_>>())).unwrap_or("not a wrapper".into()));
        }
    }
}
