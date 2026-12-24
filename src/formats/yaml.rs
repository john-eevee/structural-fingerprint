//! YAML event parser. Sequences and mappings are indexed as events arrive;
//! anchors refer to completed structural nodes and aliases copy their trees.
use super::{
    invalid,
    nodes::{boolean, open, string},
};
use crate::{
    cancel::{self, CancellationToken},
    index_pipeline::Pipeline,
    structural::{Kind, Specification, hex_digest},
    structural_index::{Id, Index, Parent},
};
use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Cursor, Read},
};
use yaml_rust2::{
    parser::{Event, Parser, Tag},
    scanner::TScalarStyle,
};

pub(super) fn parse(
    mut reader: impl BufRead,
    spec: Specification,
    threshold: Option<usize>,
    workers: usize,
    token: Option<&CancellationToken>,
) -> io::Result<Index> {
    cancel::check(token)?;
    let mut prefix = [0; 3];
    let mut length = 0;
    while length < prefix.len() {
        cancel::check(token)?;
        let count = reader.read(&mut prefix[length..])?;
        if count == 0 {
            break;
        }
        length += count;
    }
    let (encoding, skip) = match &prefix[..length] {
        [0xff, 0xfe, ..] => (Encoding::Utf16Le, 2),
        [0xfe, 0xff, ..] => (Encoding::Utf16Be, 2),
        [0xef, 0xbb, 0xbf] => (Encoding::Utf8, 3),
        _ => (Encoding::Utf8, 0),
    };
    let reader = BufReader::new(Cursor::new(prefix[skip..length].to_vec()).chain(reader));
    let mut chars = Chars {
        reader,
        encoding,
        error: None,
    };
    let result = parse_events(&mut chars, spec, threshold, workers, token);
    if let Some(error) = chars.error {
        return Err(error);
    }
    result
}

#[derive(Clone, Copy)]
enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
}

struct Chars<R> {
    reader: R,
    encoding: Encoding,
    error: Option<io::Error>,
}
impl<R: BufRead> Chars<R> {
    fn read_char(&mut self) -> io::Result<Option<char>> {
        if !matches!(self.encoding, Encoding::Utf8) {
            if self.reader.fill_buf()?.is_empty() {
                return Ok(None);
            }
            let first = self.utf16_unit()?;
            if (0xd800..=0xdbff).contains(&first) {
                let second = self.utf16_unit()?;
                return char::decode_utf16([first, second])
                    .next()
                    .transpose()
                    .map_err(invalid);
            }
            return char::decode_utf16([first])
                .next()
                .transpose()
                .map_err(invalid);
        }
        let Some(&first) = self.reader.fill_buf()?.first() else {
            return Ok(None);
        };
        let width = match first {
            0..=0x7f => 1,
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => return Err(invalid("invalid UTF-8 in YAML input")),
        };
        let mut bytes = [0; 4];
        self.reader.read_exact(&mut bytes[..width])?;
        Ok(std::str::from_utf8(&bytes[..width])
            .map_err(invalid)?
            .chars()
            .next())
    }
    fn utf16_unit(&mut self) -> io::Result<u16> {
        let mut bytes = [0; 2];
        self.reader.read_exact(&mut bytes)?;
        Ok(match self.encoding {
            Encoding::Utf16Le => u16::from_le_bytes(bytes),
            _ => u16::from_be_bytes(bytes),
        })
    }
}
impl<R: BufRead> Iterator for Chars<R> {
    type Item = char;
    fn next(&mut self) -> Option<char> {
        if self.error.is_some() {
            return None;
        }
        match self.read_char() {
            Ok(value) => value,
            Err(error) => {
                self.error = Some(error);
                None
            }
        }
    }
}

fn parse_events(
    chars: impl Iterator<Item = char>,
    spec: Specification,
    threshold: Option<usize>,
    workers: usize,
    token: Option<&CancellationToken>,
) -> io::Result<Index> {
    let mut state = State {
        parser: Parser::new(chars),
        pipeline: Pipeline::new(spec, threshold, workers, token),
        spec,
        anchors: HashMap::new(),
    };
    if state.event()? != Event::StreamStart {
        return Err(invalid("missing YAML stream start"));
    }
    match state.event()? {
        Event::StreamEnd => {
            state.scalar(None, 0, "", "", TScalarStyle::Plain, None)?;
        }
        Event::DocumentStart => {
            state.value(None, 0, "", 0)?;
            if state.event()? != Event::DocumentEnd || state.event()? != Event::StreamEnd {
                return Err(invalid("expected exactly one YAML document"));
            }
        }
        _ => return Err(invalid("missing YAML document start")),
    }
    state.pipeline.finish()
}

struct State<T> {
    parser: Parser<T>,
    pipeline: Pipeline,
    spec: Specification,
    anchors: HashMap<usize, Id>,
}
impl<T: Iterator<Item = char>> State<T> {
    fn event(&mut self) -> io::Result<Event> {
        Ok(self.parser.next_token().map_err(invalid)?.0)
    }
    fn value(
        &mut self,
        parent: Option<Parent>,
        ordinal: usize,
        identity: &str,
        depth: usize,
    ) -> io::Result<Id> {
        self.pipeline.check()?;
        if depth > 128 {
            return Err(invalid("YAML nesting limit exceeded"));
        }
        let event = self.event()?;
        let (anchor, tag) = match &event {
            Event::Scalar(_, _, anchor, tag)
            | Event::SequenceStart(anchor, tag)
            | Event::MappingStart(anchor, tag) => (*anchor, tag.as_ref()),
            Event::Alias(anchor) => {
                let source = *self
                    .anchors
                    .get(anchor)
                    .ok_or_else(|| invalid("unknown or recursive YAML anchor"))?;
                return self
                    .pipeline
                    .copy_subtree(source, parent, ordinal, identity);
            }
            _ => return Err(invalid("expected YAML value")),
        };
        let standard = tag
            .filter(|tag| tag.handle == "tag:yaml.org,2002:")
            .map(|tag| tag.suffix.as_str());
        let custom = tag.filter(|tag| {
            tag.handle != "tag:yaml.org,2002:"
                || !matches!(
                    tag.suffix.as_str(),
                    "str" | "int" | "float" | "bool" | "null" | "seq" | "map"
                )
        });
        let wrapper = if let Some(tag) = custom {
            let node = open(&mut self.pipeline, parent, ordinal, identity, Kind::Array)?;
            self.pipeline.push(node, 0, string(self.spec, "0", "tag"))?;
            self.pipeline
                .push(node, 1, string(self.spec, "1", &tag_name(tag)))?;
            Some(node)
        } else {
            None
        };
        let (inner_parent, inner_ordinal, inner_identity) =
            wrapper.map_or((parent, ordinal, identity), |node| (Some(node), 2, "2"));
        let inner = match &event {
            Event::Scalar(text, style, _, _) => self.scalar(
                inner_parent,
                inner_ordinal,
                inner_identity,
                text,
                *style,
                standard.filter(|_| custom.is_none()),
            )?,
            Event::SequenceStart(_, _) => {
                if standard.is_some_and(|tag| tag != "seq") && custom.is_none() {
                    return Err(invalid("invalid YAML sequence tag"));
                }
                self.sequence(inner_parent, inner_ordinal, inner_identity, depth)?
            }
            Event::MappingStart(_, _) => {
                if standard.is_some_and(|tag| tag != "map") && custom.is_none() {
                    return Err(invalid("invalid YAML mapping tag"));
                }
                self.mapping(inner_parent, inner_ordinal, inner_identity, depth)?
            }
            _ => return Err(invalid("expected YAML scalar or collection")),
        };
        let id = if let Some(node) = wrapper {
            self.pipeline
                .close(node.id, node.kind, parent, ordinal, identity)?;
            node.id
        } else {
            inner
        };
        if anchor != 0 {
            self.anchors.insert(anchor, id);
        }
        Ok(id)
    }
    fn scalar(
        &mut self,
        parent: Option<Parent>,
        ordinal: usize,
        identity: &str,
        text: &str,
        style: TScalarStyle,
        tag: Option<&str>,
    ) -> io::Result<Id> {
        let value = scalar(text, style, tag)?;
        let node = open(&mut self.pipeline, parent, ordinal, identity, Kind::Array)?;
        match value {
            Scalar::Null => self
                .pipeline
                .push(node, 0, string(self.spec, "0", "null"))?,
            Scalar::Boolean(value) => {
                self.pipeline
                    .push(node, 0, string(self.spec, "0", "boolean"))?;
                self.pipeline
                    .push(node, 1, boolean(self.spec, "1", value))?;
            }
            Scalar::Number(value) => {
                self.pipeline
                    .push(node, 0, string(self.spec, "0", "number"))?;
                self.pipeline
                    .push(node, 1, string(self.spec, "1", &value))?;
            }
            Scalar::String(value) => {
                self.pipeline
                    .push(node, 0, string(self.spec, "0", "string"))?;
                self.pipeline.push(node, 1, string(self.spec, "1", value))?;
            }
        }
        self.pipeline
            .close(node.id, node.kind, parent, ordinal, identity)?;
        Ok(node.id)
    }
    fn sequence(
        &mut self,
        parent: Option<Parent>,
        ordinal: usize,
        identity: &str,
        depth: usize,
    ) -> io::Result<Id> {
        let node = open(&mut self.pipeline, parent, ordinal, identity, Kind::Array)?;
        self.pipeline
            .push(node, 0, string(self.spec, "0", "sequence"))?;
        let items = open(&mut self.pipeline, Some(node), 1, "1", Kind::Array)?;
        let mut index = 0;
        while self.parser.peek().map_err(invalid)?.0 != Event::SequenceEnd {
            self.pipeline.check()?;
            self.value(Some(items), index, &index.to_string(), depth + 1)?;
            index += 1;
        }
        self.event()?;
        self.pipeline
            .close(items.id, items.kind, Some(node), 1, "1")?;
        self.pipeline
            .close(node.id, node.kind, parent, ordinal, identity)?;
        Ok(node.id)
    }
    fn mapping(
        &mut self,
        parent: Option<Parent>,
        ordinal: usize,
        identity: &str,
        depth: usize,
    ) -> io::Result<Id> {
        let node = open(&mut self.pipeline, parent, ordinal, identity, Kind::Array)?;
        self.pipeline
            .push(node, 0, string(self.spec, "0", "mapping"))?;
        let entries = open(&mut self.pipeline, Some(node), 1, "1", Kind::Object)?;
        let mut index = 0;
        while self.parser.peek().map_err(invalid)?.0 != Event::MappingEnd {
            self.pipeline.check()?;
            let pair = open(
                &mut self.pipeline,
                Some(entries),
                index,
                "pending",
                Kind::Array,
            )?;
            let key = self.value(Some(pair), 0, "0", depth + 1)?;
            let key = hex_digest(&self.pipeline.digest(key)?);
            self.pipeline.rename_open_child(entries, pair.id, &key)?;
            self.value(Some(pair), 1, "1", depth + 1)?;
            self.pipeline
                .close(pair.id, pair.kind, Some(entries), index, &key)?;
            index += 1;
        }
        self.event()?;
        self.pipeline
            .close(entries.id, entries.kind, Some(node), 1, "1")?;
        self.pipeline
            .close(node.id, node.kind, parent, ordinal, identity)?;
        Ok(node.id)
    }
}

fn tag_name(tag: &Tag) -> String {
    if tag.handle == "!" {
        format!("!{}", tag.suffix)
    } else {
        format!("{}{}", tag.handle, tag.suffix)
    }
}

enum Scalar<'a> {
    Null,
    Boolean(bool),
    Number(String),
    String(&'a str),
}
fn scalar<'a>(text: &'a str, style: TScalarStyle, tag: Option<&str>) -> io::Result<Scalar<'a>> {
    if tag.is_some_and(|tag| !matches!(tag, "str" | "int" | "float" | "bool" | "null")) {
        return Err(invalid("invalid YAML scalar tag"));
    }
    if tag == Some("str") || (tag.is_none() && style != TScalarStyle::Plain) {
        return Ok(Scalar::String(text));
    }
    let null = matches!(text, "" | "~" | "null" | "Null" | "NULL");
    let boolean = match text {
        "true" | "True" | "TRUE" => Some(true),
        "false" | "False" | "FALSE" => Some(false),
        _ => None,
    };
    if tag == Some("null") || (tag.is_none() && null) {
        return if null {
            Ok(Scalar::Null)
        } else {
            Err(invalid("invalid YAML null"))
        };
    }
    if tag == Some("bool") || (tag.is_none() && boolean.is_some()) {
        return boolean
            .map(Scalar::Boolean)
            .ok_or_else(|| invalid("invalid YAML boolean"));
    }
    if tag != Some("float") {
        if let Some(value) = integer(text) {
            return Ok(Scalar::Number(value));
        }
        if tag == Some("int") {
            return Err(invalid("invalid YAML integer"));
        }
    }
    if (tag == Some("float") || !leading_zero(text))
        && let Some(value) = float(text)
    {
        return Ok(Scalar::Number(value));
    }
    if tag.is_some() {
        return Err(invalid("invalid YAML scalar tag or value"));
    }
    Ok(Scalar::String(text))
}
fn leading_zero(text: &str) -> bool {
    let text = text.strip_prefix(['+', '-']).unwrap_or(text);
    text.len() > 1 && text.starts_with('0') && text[1..].bytes().all(|byte| byte.is_ascii_digit())
}
fn integer(text: &str) -> Option<String> {
    if leading_zero(text) {
        return None;
    }
    let negative = text.starts_with('-');
    let text = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (digits, base) = if let Some(digits) = text.strip_prefix("0x") {
        (digits, 16)
    } else if let Some(digits) = text.strip_prefix("0o") {
        (digits, 8)
    } else if let Some(digits) = text.strip_prefix("0b") {
        (digits, 2)
    } else {
        (text, 10)
    };
    if digits.starts_with(['+', '-']) {
        return None;
    }
    if negative {
        i128::from_str_radix(&format!("-{digits}"), base)
            .ok()
            .map(|number| number.to_string())
    } else {
        u128::from_str_radix(digits, base)
            .ok()
            .map(|number| number.to_string())
    }
}
fn float(text: &str) -> Option<String> {
    let unpositive = text.strip_prefix('+').unwrap_or(text);
    let value = match unpositive {
        ".inf" | ".Inf" | ".INF" => f64::INFINITY,
        _ if matches!(text, "-.inf" | "-.Inf" | "-.INF") => f64::NEG_INFINITY,
        _ if matches!(text, ".nan" | ".NaN" | ".NAN") => f64::NAN,
        _ => {
            let value = text.parse::<f64>().ok()?;
            if !value.is_finite() {
                return None;
            }
            value
        }
    };
    Some(format!("float:{:016x}", value.to_bits()))
}
