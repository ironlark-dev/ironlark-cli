use crate::{ContentHash, Hasher, ListRefusal, ListedFile, ModPath, PathRefusal};

const MARK: &str = "ironlark-file-list";

const NOT_ASCII: &str = "a byte outside ASCII";
const NO_FIRST_LINE: &str = "the first line is not `ironlark-file-list <layout>`";
const NO_LINE_FEED: &str = "the last line does not end with a line feed";
const FIELD_MISSING: &str = "a line is `<hash> <size> <path>`";
const HASH_SPELLING: &str = "the hash is not 64 lower-case hex digits";
const SIZE_SPELLING: &str = "the size is not decimal digits without a leading zero";
const OUT_OF_ORDER: &str = "the path does not come after the one before it in byte order";
const TOO_MANY: &str = "more files than the reader takes";

/// The files of one mod version, ordered by path; its bytes have one spelling and so one hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileList {
    files: Vec<ListedFile>,
}

impl FileList {
    pub const LAYOUT: u32 = 1;

    /// # Errors
    /// Two paths that break a tree rule.
    pub fn new(mut files: Vec<ListedFile>) -> Result<Self, ListRefusal> {
        files.sort_unstable_by(|left, right| left.path.cmp(&right.path));
        Self::check_tree(files.iter().map(|file| &file.path))?;
        Ok(Self { files })
    }

    /// # Errors
    /// Bytes that are not the one spelling of a file list, or paths that break a path rule.
    pub fn read(bytes: &[u8]) -> Result<Self, ListRefusal> {
        Self::read_bounded(bytes, usize::MAX)
    }

    /// As `read`, refusing a list of more than `files_max` files before it holds them.
    ///
    /// # Errors
    /// As `read`, and a list longer than `files_max`.
    pub fn read_bounded(bytes: &[u8], files_max: usize) -> Result<Self, ListRefusal> {
        let text = ListText { bytes };
        if let Some(offset) = bytes.iter().position(|byte| !byte.is_ascii()) {
            return Err(ListRefusal::Malformed {
                line: text.line_at(offset),
                what: NOT_ASCII,
            });
        }
        let Ok(written) = std::str::from_utf8(bytes) else {
            return Err(ListRefusal::Malformed {
                line: 1,
                what: NOT_ASCII,
            });
        };
        let Some(body) = written.strip_suffix('\n') else {
            let what = if written.is_empty() {
                NO_FIRST_LINE
            } else {
                NO_LINE_FEED
            };
            return Err(ListRefusal::Malformed {
                line: text.line_at(bytes.len()),
                what,
            });
        };

        let mut lines = body.split('\n');
        let layout = lines
            .next()
            .and_then(|first| first.strip_prefix(MARK))
            .and_then(|rest| rest.strip_prefix(' '))
            .and_then(Decimal::parse)
            .ok_or(ListRefusal::Malformed {
                line: 1,
                what: NO_FIRST_LINE,
            })?;
        if layout.value() != u64::from(Self::LAYOUT) {
            return Err(ListRefusal::UnknownLayout(layout.value()));
        }

        let mut files: Vec<ListedFile> = Vec::new();
        for (index, line) in lines.enumerate() {
            let malformed = |what| ListRefusal::Malformed {
                line: index + 2,
                what,
            };
            if files.len() >= files_max {
                return Err(malformed(TOO_MANY));
            }
            let file = Self::read_line(line).map_err(|refusal| match refusal {
                LineRefusal::Malformed(what) => malformed(what),
                LineRefusal::Path(refusal) => ListRefusal::Path(refusal),
            })?;
            if files
                .last()
                .is_some_and(|previous| previous.path >= file.path)
            {
                return Err(malformed(OUT_OF_ORDER));
            }
            files.push(file);
        }
        Self::check_tree(files.iter().map(|file| &file.path))?;
        Ok(Self { files })
    }

    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let lines: usize = self.files.iter().map(Self::line_len).sum();
        let mut bytes = Vec::with_capacity(Self::first_line_len() + lines);
        Self::write_first_line(&mut bytes);
        for file in &self.files {
            Self::write_line(file, &mut bytes);
        }
        bytes
    }

    /// The list's identity: the BLAKE3 hash of `to_bytes`, written into the hasher line by line.
    #[must_use]
    pub fn hash(&self) -> ContentHash {
        let mut hasher = Hasher::new();
        let mut line = Vec::with_capacity(Self::first_line_len());
        Self::write_first_line(&mut line);
        hasher.update(&line);
        for file in &self.files {
            line.clear();
            Self::write_line(file, &mut line);
            hasher.update(&line);
        }
        hasher.finish()
    }

    #[must_use]
    pub fn files(&self) -> &[ListedFile] {
        &self.files
    }

    /// The files, handed over without a copy.
    #[must_use]
    pub fn into_files(self) -> Vec<ListedFile> {
        self.files
    }

    /// The sum of the sizes; a sum past `u64::MAX` is told as `u64::MAX`, which is over every limit.
    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.files
            .iter()
            .fold(0, |total: u64, file| total.saturating_add(file.size))
    }

    /// Each hash once, in byte order: two paths with equal bytes are one file to send and store.
    #[must_use]
    pub fn distinct_hashes(&self) -> Vec<&ContentHash> {
        let mut hashes: Vec<&ContentHash> = self.files.iter().map(|file| &file.hash).collect();
        hashes.sort_unstable();
        hashes.dedup();
        hashes
    }

    const fn first_line_len() -> usize {
        MARK.len() + Decimal(Self::LAYOUT as u64).len() + 2
    }

    fn write_first_line(out: &mut Vec<u8>) {
        out.extend_from_slice(MARK.as_bytes());
        out.push(b' ');
        Decimal(u64::from(Self::LAYOUT)).write_to(out);
        out.push(b'\n');
    }

    fn line_len(file: &ListedFile) -> usize {
        ContentHash::HEX_LEN + Decimal(file.size).len() + file.path.as_str().len() + 3
    }

    fn write_line(file: &ListedFile, out: &mut Vec<u8>) {
        out.extend_from_slice(&file.hash.hex());
        out.push(b' ');
        Decimal(file.size).write_to(out);
        out.push(b' ');
        out.extend_from_slice(file.path.as_str().as_bytes());
        out.push(b'\n');
    }

    fn read_line(line: &str) -> Result<ListedFile, LineRefusal> {
        let (hash, rest) = line
            .split_once(' ')
            .ok_or(LineRefusal::Malformed(FIELD_MISSING))?;
        let (size, path) = rest
            .split_once(' ')
            .ok_or(LineRefusal::Malformed(FIELD_MISSING))?;
        Ok(ListedFile {
            hash: hash
                .parse()
                .map_err(|_| LineRefusal::Malformed(HASH_SPELLING))?,
            size: Decimal::parse(size)
                .ok_or(LineRefusal::Malformed(SIZE_SPELLING))?
                .value(),
            path: ModPath::parse(path).map_err(LineRefusal::Path)?,
        })
    }
}

enum LineRefusal {
    Malformed(&'static str),
    Path(PathRefusal),
}

/// A size or a layout number in its one spelling: digits only, no sign, no leading zero but `0` itself.
#[derive(Clone, Copy)]
struct Decimal(u64);

impl Decimal {
    fn parse(text: &str) -> Option<Self> {
        let canonical = !text.is_empty()
            && text.bytes().all(|byte| byte.is_ascii_digit())
            && (text == "0" || !text.starts_with('0'));
        if !canonical {
            return None;
        }
        text.parse().ok().map(Self)
    }

    const fn value(self) -> u64 {
        self.0
    }

    const fn len(self) -> usize {
        match self.0.checked_ilog10() {
            Some(log) => log as usize + 1,
            None => 1,
        }
    }

    fn write_to(self, out: &mut Vec<u8>) {
        let start = out.len();
        let mut rest = self.0;
        loop {
            out.push(b'0' + (rest % 10) as u8);
            rest /= 10;
            if rest == 0 {
                break;
            }
        }
        if let Some(digits) = out.get_mut(start..) {
            digits.reverse();
        }
    }
}

/// The bytes of a list being read, to name the line a refusal is on.
struct ListText<'a> {
    bytes: &'a [u8],
}

impl ListText<'_> {
    /// The line, counted from 1, that holds the byte at `offset`.
    fn line_at(&self, offset: usize) -> usize {
        self.bytes
            .get(..offset)
            .map_or(1, |before| before.split(|byte| *byte == b'\n').count())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(path: &str, bytes: &[u8]) -> ListedFile {
        match ModPath::parse(path) {
            Ok(path) => ListedFile {
                path,
                size: bytes.len() as u64,
                hash: ContentHash::of(bytes),
            },
            Err(refusal) => panic!("{refusal}"),
        }
    }

    fn made(files: Vec<ListedFile>) -> FileList {
        match FileList::new(files) {
            Ok(list) => list,
            Err(refusal) => panic!("{refusal}"),
        }
    }

    fn refusal(text: &str) -> ListRefusal {
        match FileList::read(text.as_bytes()) {
            Ok(list) => panic!("read as {list:?}"),
            Err(refusal) => refusal,
        }
    }

    fn line(text: &str) -> String {
        format!("ironlark-file-list 1\n{text}\n")
    }

    fn malformed(line: usize, what: &'static str) -> ListRefusal {
        ListRefusal::Malformed { line, what }
    }

    #[test]
    fn a_list_is_written_in_path_order_and_read_back_byte_for_byte() {
        let list = made(vec![
            listed("mod.toml", b"[mod]\n"),
            listed("echo_server.wasm", b"\0asm"),
            listed("models/door.glb", b""),
        ]);
        let bytes = list.to_bytes();
        let expected = format!(
            "ironlark-file-list 1\n{} 4 echo_server.wasm\n{} 6 mod.toml\n{} 0 models/door.glb\n",
            ContentHash::of(b"\0asm"),
            ContentHash::of(b"[mod]\n"),
            ContentHash::of(b""),
        );
        assert_eq!(String::from_utf8_lossy(&bytes), expected);
        assert_eq!(bytes.len(), bytes.capacity());
        match FileList::read(&bytes) {
            Ok(read) => {
                assert_eq!(read, list);
                assert_eq!(read.to_bytes(), bytes);
            }
            Err(refusal) => panic!("{refusal}"),
        }
    }

    #[test]
    fn a_list_with_no_files_is_one_line() {
        let list = made(Vec::new());
        assert_eq!(list.to_bytes(), b"ironlark-file-list 1\n");
        assert_eq!(FileList::read(b"ironlark-file-list 1\n"), Ok(list));
    }

    #[test]
    fn sizes_add_up_and_equal_bytes_are_one_hash() {
        let list = made(vec![
            listed("a.glb", b"same"),
            listed("b.glb", b"same"),
            listed("mod.toml", b"[mod]"),
        ]);
        assert_eq!(list.total_bytes(), 13);
        assert_eq!(list.distinct_hashes().len(), 2);
        assert_eq!(list.files().len(), 3);
    }

    #[test]
    fn a_size_of_ten_digits_or_more_is_written_whole() {
        let mut file = listed("big.glb", b"");
        file.size = 4_294_967_296;
        let bytes = made(vec![file]).to_bytes();
        assert!(String::from_utf8_lossy(&bytes).ends_with(" 4294967296 big.glb\n"));
        assert_eq!(bytes.len(), bytes.capacity());
    }

    #[test]
    fn another_layout_is_unknown_not_malformed() {
        assert_eq!(
            refusal("ironlark-file-list 2\n"),
            ListRefusal::UnknownLayout(2)
        );
    }

    #[test]
    fn a_first_line_out_of_the_form_is_malformed() {
        for text in [
            "",
            "ironlark-file-list\n",
            "ironlark-file-list 01\n",
            "ironlark-file-list  1\n",
            "Ironlark-file-list 1\n",
            "ironlark-file-list 1\r\n",
        ] {
            assert_eq!(refusal(text), malformed(1, NO_FIRST_LINE), "{text:?}");
        }
    }

    #[test]
    fn every_other_spelling_of_a_line_is_refused() {
        let hash = ContentHash::of(b"x").to_string();
        let upper = hash.to_ascii_uppercase();
        for (text, what) in [
            (format!("{upper} 1 a.glb"), HASH_SPELLING),
            (format!("{hash} 01 a.glb"), SIZE_SPELLING),
            (format!("{hash} +1 a.glb"), SIZE_SPELLING),
            (format!("{hash}  1 a.glb"), SIZE_SPELLING),
            (format!("{hash} 18446744073709551616 a.glb"), SIZE_SPELLING),
            (format!("{hash} 1"), FIELD_MISSING),
            (String::new(), FIELD_MISSING),
        ] {
            assert_eq!(refusal(&line(&text)), malformed(2, what), "{text:?}");
        }
    }

    #[test]
    fn a_carriage_return_is_refused() {
        let hash = ContentHash::of(b"x");
        assert!(matches!(
            refusal(&format!("ironlark-file-list 1\n{hash} 1 a.glb\r\n")),
            ListRefusal::Path(_)
        ));
    }

    #[test]
    fn a_missing_final_line_feed_is_refused() {
        let hash = ContentHash::of(b"x");
        assert_eq!(
            refusal(&format!("ironlark-file-list 1\n{hash} 1 a.glb")),
            malformed(2, NO_LINE_FEED)
        );
    }

    #[test]
    fn paths_out_of_order_or_twice_are_refused() {
        let hash = ContentHash::of(b"x");
        for text in [
            format!("{hash} 1 b.glb\n{hash} 1 a.glb"),
            format!("{hash} 1 a.glb\n{hash} 1 a.glb"),
        ] {
            assert_eq!(refusal(&line(&text)), malformed(3, OUT_OF_ORDER));
        }
    }

    #[test]
    fn a_byte_outside_ascii_is_refused_on_its_line() {
        let mut bytes = line(&format!("{} 1 a.glb", ContentHash::of(b"x"))).into_bytes();
        bytes.insert(bytes.len() - 3, 0xff);
        assert_eq!(FileList::read(&bytes), Err(malformed(2, NOT_ASCII)));
    }

    #[test]
    fn path_and_tree_rules_hold_in_a_read_list() {
        let hash = ContentHash::of(b"x");
        assert!(matches!(
            refusal(&line(&format!("{hash} 1 a//b"))),
            ListRefusal::Path(_)
        ));
        assert!(matches!(
            refusal(&line(&format!("{hash} 1 A.glb\n{hash} 1 a.glb"))),
            ListRefusal::Tree(_)
        ));
    }

    #[test]
    fn made_lists_hold_the_tree_rules() {
        let refused = FileList::new(vec![listed("Model.glb", b""), listed("model.glb", b"")]);
        assert!(matches!(refused, Err(ListRefusal::Tree(_))));
    }

    #[test]
    fn the_hash_is_the_hash_of_the_bytes() {
        let list = made(vec![
            listed("mod.toml", b"[mod]\n"),
            listed("a/b.glb", b"b"),
        ]);
        assert_eq!(list.hash(), ContentHash::of(&list.to_bytes()));
        assert_eq!(
            made(Vec::new()).hash(),
            ContentHash::of(b"ironlark-file-list 1\n")
        );
    }

    #[test]
    fn a_bounded_read_refuses_a_longer_list() {
        let bytes = made(vec![listed("a.glb", b"a"), listed("b.glb", b"b")]).to_bytes();
        assert!(FileList::read_bounded(&bytes, 2).is_ok());
        assert_eq!(
            FileList::read_bounded(&bytes, 1),
            Err(malformed(3, TOO_MANY))
        );
    }

    #[test]
    fn the_tree_rules_hold_over_paths_alone() {
        let paths: Vec<ModPath> = ["Model.glb", "model.glb"]
            .iter()
            .map(|text| match ModPath::parse(text) {
                Ok(path) => path,
                Err(refusal) => panic!("{refusal}"),
            })
            .collect();
        assert!(matches!(
            FileList::check_tree(&paths),
            Err(ListRefusal::Tree(_))
        ));
        assert!(FileList::check_tree(paths.iter().take(1)).is_ok());
    }

    #[test]
    fn the_files_are_handed_over_in_path_order() {
        let list = made(vec![listed("b.glb", b"b"), listed("a.glb", b"a")]);
        let paths: Vec<String> = list
            .into_files()
            .into_iter()
            .map(|file| file.path.into_string())
            .collect();
        assert_eq!(paths, ["a.glb", "b.glb"]);
    }
}
