//! Outlook's data files (.pst and .ost), read only: MS-PST, and the layout of Outlook 2013 and
//! later with pages of 4 KiB. What is damaged is left out; the rest still comes in.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

type R<T> = Result<T, String>;

/// The substitution tables of MS-PST 5.1 (R, S and I).
static KEY: [u8; 768] = [
    65, 54, 19, 98, 168, 33, 110, 187, 244, 22, 204, 4, 127, 100, 232, 93, 30, 242, 203, 42, 116, 197, 94, 53, 210, 149, 71, 158, 150, 45, 154, 136,
    76, 125, 132, 63, 219, 172, 49, 182, 72, 95, 246, 196, 216, 57, 139, 231, 35, 59, 56, 142, 200, 193, 223, 37, 177, 32, 165, 70, 96, 78, 156, 251,
    170, 211, 86, 81, 69, 124, 85, 0, 7, 201, 43, 157, 133, 155, 9, 160, 143, 173, 179, 15, 99, 171, 137, 75, 215, 167, 21, 90, 113, 102, 66, 191,
    38, 74, 107, 152, 250, 234, 119, 83, 178, 112, 5, 44, 253, 89, 58, 134, 126, 206, 6, 235, 130, 120, 87, 199, 141, 67, 175, 180, 28, 212, 91, 205,
    226, 233, 39, 79, 195, 8, 114, 128, 207, 176, 239, 245, 40, 109, 190, 48, 77, 52, 146, 213, 14, 60, 34, 50, 229, 228, 249, 159, 194, 209, 10, 129,
    18, 225, 238, 145, 131, 118, 227, 151, 230, 97, 138, 23, 121, 164, 183, 220, 144, 122, 92, 140, 2, 166, 202, 105, 222, 80, 26, 17, 147, 185, 82, 135,
    88, 252, 237, 29, 55, 73, 27, 106, 224, 41, 51, 153, 189, 108, 217, 148, 243, 64, 84, 111, 240, 198, 115, 184, 214, 62, 101, 24, 68, 31, 221, 103,
    16, 241, 12, 25, 236, 174, 3, 161, 20, 123, 169, 11, 255, 248, 163, 192, 162, 1, 247, 46, 188, 36, 104, 117, 13, 254, 186, 47, 181, 208, 218, 61,
    20, 83, 15, 86, 179, 200, 122, 156, 235, 101, 72, 23, 22, 21, 159, 2, 204, 84, 124, 131, 0, 13, 12, 11, 162, 98, 168, 118, 219, 217, 237, 199,
    197, 164, 220, 172, 133, 116, 214, 208, 167, 155, 174, 154, 150, 113, 102, 195, 99, 153, 184, 221, 115, 146, 142, 132, 125, 165, 94, 209, 93, 147, 177, 87,
    81, 80, 128, 137, 82, 148, 79, 78, 10, 107, 188, 141, 127, 110, 71, 70, 65, 64, 68, 1, 17, 203, 3, 63, 247, 244, 225, 169, 143, 60, 58, 249,
    251, 240, 25, 48, 130, 9, 46, 201, 157, 160, 134, 73, 238, 111, 77, 109, 196, 45, 129, 52, 37, 135, 27, 136, 170, 252, 6, 161, 18, 56, 253, 76,
    66, 114, 100, 19, 55, 36, 106, 117, 119, 67, 255, 230, 180, 75, 54, 92, 228, 216, 53, 61, 69, 185, 44, 236, 183, 49, 43, 41, 7, 104, 163, 14,
    105, 123, 24, 158, 33, 57, 190, 40, 26, 91, 120, 245, 35, 202, 42, 176, 175, 62, 254, 4, 140, 231, 229, 152, 50, 149, 211, 246, 74, 232, 166, 234,
    233, 243, 213, 47, 112, 32, 242, 31, 5, 103, 173, 85, 16, 206, 205, 227, 39, 59, 218, 186, 215, 194, 38, 212, 145, 29, 210, 28, 34, 51, 248, 250,
    241, 90, 239, 207, 144, 182, 139, 181, 189, 192, 191, 8, 151, 30, 108, 226, 97, 224, 198, 193, 89, 171, 187, 88, 222, 95, 223, 96, 121, 126, 178, 138,
    71, 241, 180, 230, 11, 106, 114, 72, 133, 78, 158, 235, 226, 248, 148, 83, 224, 187, 160, 2, 232, 90, 9, 171, 219, 227, 186, 198, 124, 195, 16, 221,
    57, 5, 150, 48, 245, 55, 96, 130, 140, 201, 19, 74, 107, 29, 243, 251, 143, 38, 151, 202, 145, 23, 1, 196, 50, 45, 110, 49, 149, 255, 217, 35,
    209, 0, 94, 121, 220, 68, 59, 26, 40, 197, 97, 87, 32, 144, 61, 131, 185, 67, 190, 103, 210, 70, 66, 118, 192, 109, 91, 126, 178, 15, 22, 41,
    60, 169, 3, 84, 13, 218, 93, 223, 246, 183, 199, 98, 205, 141, 6, 211, 105, 92, 134, 214, 20, 247, 165, 102, 117, 172, 177, 233, 69, 33, 112, 12,
    135, 159, 116, 164, 34, 76, 111, 191, 31, 86, 170, 46, 179, 120, 51, 80, 176, 163, 146, 188, 207, 25, 28, 167, 99, 203, 30, 77, 62, 75, 27, 155,
    79, 231, 240, 238, 173, 58, 181, 89, 4, 234, 64, 85, 37, 81, 229, 122, 137, 56, 104, 82, 123, 252, 39, 174, 215, 189, 250, 7, 244, 204, 142, 95,
    239, 53, 156, 132, 43, 21, 213, 119, 52, 73, 182, 18, 10, 127, 113, 136, 253, 157, 24, 65, 125, 147, 216, 88, 44, 206, 254, 36, 175, 222, 184, 54,
    200, 161, 128, 166, 153, 152, 168, 47, 14, 129, 101, 115, 228, 194, 162, 138, 212, 225, 17, 208, 8, 139, 42, 242, 237, 154, 100, 63, 193, 108, 249, 236,
];

fn le16(b: &[u8], at: usize) -> usize {
    b.get(at..at + 2).map_or(0, |x| u16::from_le_bytes([x[0], x[1]]) as usize)
}
fn le32(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map_or(0, |x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
}
fn le64(b: &[u8], at: usize) -> u64 {
    le32(b, at) as u64 | (le32(b, at + 4) as u64) << 32
}

#[derive(Clone, Copy, PartialEq)]
enum Form {
    /// Outlook 97 to 2002
    Ansi,
    Unicode,
    /// .ost of Outlook 2013 and later
    Large,
}

#[derive(Clone, Copy)]
struct Block {
    at: u64,
    size: usize,
    /// its size once unpacked (Large only)
    full: usize,
}

#[derive(Clone, Copy)]
struct Node {
    data: u64,
    sub: u64,
    parent: u32,
}

/// A value: its type, and its bytes as they are in the file.
#[derive(Clone, Debug, Default)]
pub struct Val {
    pub kind: u16,
    pub data: Vec<u8>,
}

pub type Props = HashMap<u16, Val>;

impl Val {
    pub fn int(&self) -> i64 {
        match self.kind {
            2 => le16(&self.data, 0) as i16 as i64,
            0x0b => (self.data.first().copied().unwrap_or(0) != 0) as i64,
            0x14 | 0x40 | 6 => le64(&self.data, 0) as i64,
            _ => le32(&self.data, 0) as i32 as i64,
        }
    }
    /// A moment, in milliseconds since 1970.
    pub fn time(&self) -> Option<i64> {
        let t = le64(&self.data, 0) as i64;
        (self.kind == 0x40 && t > 0).then(|| t / 10_000 - 11_644_473_600_000).filter(|ms| (-2_000_000_000_000..8_000_000_000_000).contains(ms))
    }
    pub fn text(&self, page: &'static encoding_rs::Encoding) -> String {
        let s = if self.kind == 0x1f {
            let u: Vec<u16> = self.data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            String::from_utf16_lossy(&u)
        } else {
            page.decode(&self.data).0.into_owned()
        };
        s.trim_end_matches('\0').to_string()
    }
}

/// An email, contact, event... with everything that belongs to it.
#[derive(Default)]
pub struct Item {
    pub props: Props,
    pub people: Vec<Props>,
    /// each file, and the item in it when an email was attached
    pub files: Vec<(Props, Option<Box<Item>>)>,
}

pub struct Folder {
    /// "Inbox", "Projects/2026"
    pub path: String,
    pub items: Vec<u32>,
    pub trash: bool,
}

pub struct Pst {
    file: File,
    form: Form,
    crypt: u8,
    nodes: BTreeMap<u32, Node>,
    blocks: HashMap<u64, Block>,
    /// numbers of named fields: (which set, which field) -> the number in this file
    pub names: HashMap<([u8; 16], u32), u16>,
}

/// A heap: small pieces of data in one or more blocks (MS-PST 2.3.1).
struct Heap {
    blocks: Vec<Vec<u8>>,
    large: bool,
}

impl Heap {
    fn get(&self, hid: u32) -> Option<&[u8]> {
        if hid & 0x1f != 0 || hid == 0 {
            return None;
        }
        let (n, block) = if self.large { ((hid >> 5) & 0x3fff, hid >> 19) } else { ((hid >> 5) & 0x7ff, hid >> 16) };
        let b = self.blocks.get(block as usize)?;
        let map = le16(b, 0);
        let count = le16(b, map);
        let n = n as usize;
        if n == 0 || n > count {
            return None;
        }
        b.get(le16(b, map + 2 + n * 2)..le16(b, map + 4 + n * 2))
    }

    fn root(&self) -> u32 {
        self.blocks.first().map_or(0, |b| le32(b, 4))
    }

    /// The records of a small tree in the heap: (key, value).
    fn records(&self, head: u32) -> Vec<(u32, Vec<u8>)> {
        let Some(h) = self.get(head).filter(|h| h.len() >= 8 && h[0] == 0xb5) else { return vec![] };
        let (key, val, levels, top) = (h[1] as usize, h[2] as usize, h[3], le32(h, 4));
        if !matches!(key, 2 | 4) {
            return vec![];
        }
        let mut todo = vec![(top, levels)];
        let mut out = vec![];
        while let Some((hid, level)) = todo.pop() {
            let Some(b) = self.get(hid) else { continue };
            let size = key + if level > 0 { 4 } else { val };
            for r in b.chunks_exact(size) {
                if level > 0 {
                    todo.push((le32(r, key), level - 1));
                } else {
                    out.push((if key == 2 { le16(r, 0) as u32 } else { le32(r, 0) }, r[key..].to_vec()));
                }
            }
            if out.len() > 2_000_000 || todo.len() > 200_000 {
                break; // a damaged file that goes round in circles
            }
        }
        out
    }
}

/// Fields that programs name themselves: the list of sets and the list of names, as numbers in
/// this file. The same form is used in .msg files.
pub fn names_of(guids: &[u8], list: &[u8]) -> HashMap<([u8; 16], u32), u16> {
    let mut out = HashMap::new();
    for e in list.chunks_exact(8) {
        let set = le16(e, 4);
        if set & 1 != 0 || set >> 1 < 3 {
            continue; // named by a word, or one of the two general sets
        }
        if let Some(g) = guids.get((set / 2 - 3) * 16..(set / 2 - 2) * 16).and_then(|g| g.try_into().ok()) {
            out.insert((g, le32(e, 0)), 0x8000 + le16(e, 6) as u16);
        }
    }
    out
}

impl Pst {
    pub fn open(path: &Path) -> R<Pst> {
        let mut file = File::open(path).map_err(|e| format!("The file could not be opened: {e}"))?;
        let mut h = [0u8; 564];
        file.read_exact(&mut h).map_err(|_| "This is not an Outlook data file.")?;
        if &h[0..4] != b"!BDN" {
            return Err("This is not an Outlook data file (.pst or .ost).".into());
        }
        let form = match le16(&h, 10) {
            14 | 15 => Form::Ansi,
            36.. => Form::Large,
            _ => Form::Unicode,
        };
        let (n, b, crypt) = if form == Form::Ansi { (le32(&h, 188) as u64, le32(&h, 196) as u64, h[461]) } else { (le64(&h, 224), le64(&h, 240), h[513]) };
        if crypt > 2 {
            return Err("This Outlook file is locked with Windows' own encryption and can't be read by other apps.".into());
        }
        let mut p = Pst { file, form, crypt, nodes: BTreeMap::new(), blocks: HashMap::new(), names: HashMap::new() };
        for e in p.tree(b)? {
            let (id, block) = match form {
                Form::Ansi => (le32(&e, 0) as u64, Block { at: le32(&e, 4) as u64, size: le16(&e, 8), full: 0 }),
                Form::Unicode => (le64(&e, 0), Block { at: le64(&e, 8), size: le16(&e, 16), full: 0 }),
                Form::Large => (le64(&e, 0), Block { at: le64(&e, 8), size: le16(&e, 16), full: le16(&e, 18) }),
            };
            p.blocks.insert(id & !1, block);
        }
        for e in p.tree(n)? {
            let node = if form == Form::Ansi { Node { data: le32(&e, 4) as u64, sub: le32(&e, 8) as u64, parent: le32(&e, 12) } } else { Node { data: le64(&e, 8), sub: le64(&e, 16), parent: le32(&e, 24) } };
            p.nodes.insert(le32(&e, 0), node);
        }
        if p.nodes.is_empty() {
            return Err("This Outlook file is damaged: its list of contents is missing. Outlook's own repair tool (scanpst.exe) may help.".into());
        }
        p.names = p.read_names();
        Ok(p)
    }

    /// Every entry at the bottom of one of the file's two big trees.
    fn tree(&mut self, top: u64) -> R<Vec<Vec<u8>>> {
        let mut out = vec![];
        let mut todo = vec![top];
        let mut seen = std::collections::HashSet::new();
        while let Some(at) = todo.pop() {
            if !seen.insert(at) {
                continue;
            }
            let mut page = vec![0u8; if self.form == Form::Large { 4096 } else { 512 }];
            if self.file.seek(SeekFrom::Start(at)).is_err() || self.file.read_exact(&mut page).is_err() {
                continue;
            }
            let (count, size, level) = match self.form {
                Form::Ansi => (page[496] as usize, page[498] as usize, page[499]),
                Form::Unicode => (page[488] as usize, page[490] as usize, page[491]),
                Form::Large => (le16(&page, 4056), page[4060] as usize, page[4061]),
            };
            if size == 0 || level > 16 {
                continue;
            }
            for e in page.chunks_exact(size).take(count) {
                if level > 0 {
                    todo.push(if self.form == Form::Ansi { le32(e, 8) as u64 } else { le64(e, 16) });
                } else {
                    out.push(e.to_vec());
                }
            }
        }
        Ok(out)
    }

    fn block(&mut self, id: u64) -> R<Vec<u8>> {
        let b = *self.blocks.get(&(id & !1)).ok_or("a part of the file is missing")?;
        let mut d = vec![0u8; b.size];
        self.file.seek(SeekFrom::Start(b.at)).map_err(|e| e.to_string())?;
        self.file.read_exact(&mut d).map_err(|_| "the file ends too early")?;
        if self.form == Form::Large && b.full != b.size && b.full > 0 {
            let mut u = Vec::with_capacity(b.full);
            flate2::read::ZlibDecoder::new(&d[..]).take(b.full as u64).read_to_end(&mut u).map_err(|_| "a packed part is damaged")?;
            d = u;
        }
        if id & 2 == 0 {
            match self.crypt {
                1 => d.iter_mut().for_each(|b| *b = KEY[512 + *b as usize]),
                2 => {
                    let k = id as u32;
                    let mut key = (k ^ (k >> 16)) as u16;
                    for b in d.iter_mut() {
                        let (lo, hi) = (key as u8, (key >> 8) as u8);
                        let x = KEY[b.wrapping_add(lo) as usize].wrapping_add(hi);
                        let x = KEY[256 + x as usize].wrapping_sub(hi);
                        *b = KEY[512 + x as usize].wrapping_sub(lo);
                        key = key.wrapping_add(1);
                    }
                }
                _ => {}
            }
        }
        Ok(d)
    }

    /// The blocks of one piece of data, in order.
    fn parts(&mut self, id: u64) -> R<Vec<Vec<u8>>> {
        let mut out = vec![];
        if id != 0 {
            self.collect(id, 0, &mut out)?;
        }
        Ok(out)
    }

    fn collect(&mut self, id: u64, depth: u8, out: &mut Vec<Vec<u8>>) -> R<()> {
        let b = self.block(id)?;
        if id & 2 == 0 || b.first() != Some(&1) {
            out.push(b);
            return Ok(());
        }
        if depth > 3 {
            return Err("a part of the file is damaged".into());
        }
        let size = if self.form == Form::Ansi { 4 } else { 8 };
        for e in b[8.min(b.len())..].chunks_exact(size).take(le16(&b, 2)) {
            self.collect(if size == 4 { le32(e, 0) as u64 } else { le64(e, 0) }, depth + 1, out)?;
        }
        Ok(())
    }

    /// The nodes that belong to one node.
    fn below(&mut self, id: u64) -> HashMap<u32, Node> {
        let mut out = HashMap::new();
        let mut todo = if id == 0 { vec![] } else { vec![(id, 0)] };
        while let Some((id, depth)) = todo.pop() {
            let Ok(b) = self.block(id) else { continue };
            if b.first() != Some(&2) || depth > 4 {
                continue;
            }
            let ansi = self.form == Form::Ansi;
            let (head, size) = match (ansi, b[1]) { (true, 0) => (4, 12), (true, _) => (4, 8), (false, 0) => (8, 24), (false, _) => (8, 16) };
            for e in b[head.min(b.len())..].chunks_exact(size).take(le16(&b, 2)) {
                let at = |n: usize| if ansi { le32(e, n * 4) as u64 } else { le64(e, n * 8) };
                if b[1] == 0 {
                    out.insert(le32(e, 0), Node { data: at(1), sub: at(2), parent: 0 });
                } else {
                    todo.push((at(1), depth + 1));
                }
            }
        }
        out
    }

    fn heap(&mut self, n: Node) -> R<Heap> {
        let blocks = self.parts(n.data)?;
        if blocks.first().is_none_or(|b| b.len() < 12 || b[2] != 0xec) {
            return Err("an item is damaged".into());
        }
        Ok(Heap { blocks, large: self.form == Form::Large })
    }

    /// The value behind a number that stands for a place in the heap or for a node of its own.
    fn far(&mut self, h: &Heap, sub: &HashMap<u32, Node>, id: u32) -> Vec<u8> {
        if id == 0 {
            return vec![];
        }
        if id & 0x1f == 0 {
            return h.get(id).map(<[u8]>::to_vec).unwrap_or_default();
        }
        let Some(n) = sub.get(&id).copied() else { return vec![] };
        // a file with a hole in it is better than none, but it must not look whole
        self.parts(n.data).map(|p| p.concat()).unwrap_or_default()
    }

    fn props(&mut self, n: Node) -> R<(Props, HashMap<u32, Node>)> {
        let h = self.heap(n)?;
        let sub = self.below(n.sub);
        let mut out = Props::new();
        for (id, r) in h.records(h.root()) {
            let kind = le16(&r, 0) as u16;
            let v = le32(&r, 2);
            let data = if matches!(kind, 1 | 2 | 3 | 4 | 0x0a | 0x0b) { r[2..6].to_vec() } else { self.far(&h, &sub, v) };
            out.insert(id as u16, Val { kind, data });
        }
        Ok((out, sub))
    }

    /// The rows of a table; each knows its number (field 0).
    fn table(&mut self, n: Node) -> R<Vec<Props>> {
        let h = self.heap(n)?;
        let sub = self.below(n.sub);
        let Some(info) = h.get(h.root()).filter(|i| i.len() >= 22 && i[0] == 0x7c).map(<[u8]>::to_vec) else { return Ok(vec![]) };
        let (cols, bits, size, rows) = (info[1] as usize, le16(&info, 6), le16(&info, 8), le32(&info, 14));
        if size == 0 || rows == 0 {
            return Ok(vec![]);
        }
        let blocks = if rows & 0x1f == 0 { h.get(rows).map(|b| vec![b.to_vec()]).unwrap_or_default() } else { sub.get(&rows).copied().map(|n| self.parts(n.data)).transpose()?.unwrap_or_default() };
        let mut out = vec![];
        // a row never runs from one block into the next
        for r in blocks.iter().flat_map(|b| b.chunks_exact(size)) {
            let mut p = Props::new();
            for c in info[22..].chunks_exact(8).take(cols) {
                let (kind, id, at, len, bit) = (le16(c, 0) as u16, le16(c, 2) as u16, le16(c, 4), c[6] as usize, c[7] as usize);
                if r.get(bits + bit / 8).is_none_or(|b| b & (0x80 >> (bit % 8)) == 0) {
                    continue;
                }
                let Some(cell) = r.get(at..at + len) else { continue };
                let small = matches!(kind, 1 | 2 | 3 | 4 | 5 | 6 | 7 | 0x0a | 0x0b | 0x14 | 0x40);
                let data = if small { cell.to_vec() } else { self.far(&h, &sub, le32(cell, 0)) };
                p.insert(id, Val { kind, data });
            }
            out.push(p);
        }
        Ok(out)
    }

    fn read_names(&mut self) -> HashMap<([u8; 16], u32), u16> {
        let Some((p, _)) = self.nodes.get(&0x61).copied().and_then(|n| self.props(n).ok()) else { return HashMap::new() };
        let empty = Val::default();
        names_of(&p.get(&2).unwrap_or(&empty).data, &p.get(&3).unwrap_or(&empty).data)
    }

    /// What kind of thing an item is ("IPM.Note"), without reading the rest of it.
    pub fn class(&mut self, id: u32) -> String {
        let Some(n) = self.nodes.get(&id).copied() else { return String::new() };
        let Ok(h) = self.heap(n) else { return String::new() };
        h.records(h.root()).iter().find(|r| r.0 == 0x1a).and_then(|(_, r)| Some(Val { kind: le16(r, 0) as u16, data: h.get(le32(r, 2))?.to_vec() })).map(|v| v.text(encoding_rs::WINDOWS_1252)).unwrap_or_default()
    }

    pub fn item(&mut self, id: u32) -> R<Item> {
        let n = *self.nodes.get(&id).ok_or("an item is missing")?;
        self.item_of(n, 0)
    }

    fn item_of(&mut self, n: Node, depth: u8) -> R<Item> {
        let (props, sub) = self.props(n)?;
        let people = sub.get(&0x692).copied().map(|n| self.table(n).unwrap_or_default()).unwrap_or_default();
        let mut ids: Vec<u32> = sub.keys().copied().filter(|k| k & 0x1f == 5).collect();
        ids.sort_unstable();
        let mut files = vec![];
        for id in ids {
            let Ok((mut p, below)) = self.props(sub[&id]) else { continue };
            // the data is a thing of its own: an email, or something that another program put there
            let mut inner = None;
            if let Some(v) = p.get(&0x3701).filter(|v| v.kind == 0x0d) {
                let node = below.get(&le32(&v.data, 0)).copied();
                if p.get(&0x3705).map(Val::int) == Some(5) && depth < 4 {
                    inner = node.and_then(|n| self.item_of(n, depth + 1).ok()).map(Box::new);
                } else if let Some(d) = node.and_then(|n| self.parts(n.data).ok()) {
                    p.insert(0x3701, Val { kind: 0x102, data: d.concat() });
                }
            }
            files.push((p, inner));
        }
        Ok(Item { props, people, files })
    }

    /// The folders a person sees in Outlook, with the numbers of what is in them.
    pub fn folders(&mut self) -> R<Vec<Folder>> {
        let store = self.nodes.get(&0x21).copied().and_then(|n| self.props(n).ok()).map(|p| p.0).unwrap_or_default();
        let end = |k: u16| store.get(&k).filter(|v| v.data.len() >= 24).map(|v| le32(&v.data, 20));
        let (top, bin) = (end(0x35e0).unwrap_or(0x122), end(0x35e3).unwrap_or(0));
        let mut kids: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for (id, n) in &self.nodes {
            // folders (2) and items (4) know what they are in; the top folder is in itself
            if matches!(id & 0x1f, 2 | 4) && n.parent != *id {
                kids.entry(n.parent).or_default().push(*id);
            }
        }
        // a file whose top folder is lost still has the rest
        let top = if kids.contains_key(&top) { top } else { 0x122 };
        let mut out = vec![];
        let mut todo = vec![(top, String::new(), false)];
        let mut seen = std::collections::HashSet::new();
        while let Some((id, path, trash)) = todo.pop() {
            if !seen.insert(id) {
                continue;
            }
            let list = kids.get(&id).cloned().unwrap_or_default();
            let mut names = vec![];
            for k in list.iter().filter(|k| *k & 0x1f == 2) {
                let p = self.nodes.get(k).copied().and_then(|n| self.props(n).ok()).map(|p| p.0).unwrap_or_default();
                let name = p.get(&0x3001).map(|v| v.text(encoding_rs::WINDOWS_1252)).unwrap_or_default().trim().replace('/', "-");
                names.push((if name.is_empty() { "Folder".into() } else { name }, *k));
            }
            names.sort_by(|a, b| b.0.to_lowercase().cmp(&a.0.to_lowercase()));
            for (name, k) in names {
                todo.push((k, if path.is_empty() { name } else { format!("{path}/{name}") }, trash || k == bin));
            }
            let items: Vec<u32> = list.into_iter().filter(|k| k & 0x1f == 4).collect();
            if !path.is_empty() {
                // an .ost keeps the person's folders two steps down
                let path = path.split_once("/IPM_SUBTREE").map_or(path.as_str(), |p| p.1).trim_start_matches('/').to_string();
                if path.is_empty() {
                    continue;
                }
                out.push(Folder { path, items, trash });
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Real Outlook files: TAMURT_TEST_PST=<folder with them> cargo test --lib pst::tests::real -- --nocapture
    #[test]
    fn real_ones() {
        let Some(dir) = std::env::var_os("TAMURT_TEST_PST") else { return };
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let t = std::time::Instant::now();
            let mut p = Pst::open(&e.path()).unwrap_or_else(|x| panic!("{:?}: {x}", e.path()));
            println!("== {:?} names {}", e.file_name(), p.names.len());
            for f in p.folders().unwrap() {
                let (mut classes, mut bad, mut files, mut inner, mut people, mut empty) = (BTreeMap::<String, usize>::new(), 0, 0, 0, 0, 0);
                for id in &f.items {
                    match p.item(*id) {
                        Ok(i) => {
                            *classes.entry(i.props.get(&0x1a).map(|v| v.text(encoding_rs::WINDOWS_1252)).unwrap_or("?".into())).or_default() += 1;
                            files += i.files.len();
                            inner += i.files.iter().filter(|f| f.1.is_some()).count();
                            empty += i.files.iter().filter(|f| f.1.is_none() && f.0.get(&0x3701).is_none_or(|v| v.data.is_empty())).count();
                            people += i.people.len();
                        }
                        Err(_) => bad += 1,
                    }
                }
                if !f.items.is_empty() { println!("{}{}: {classes:?} files {files} (emails {inner}, empty {empty}) people {people} bad {bad}", f.path, if f.trash { " [trash]" } else { "" }); }
            }
            println!("{:?}", t.elapsed());
        }
    }
}
