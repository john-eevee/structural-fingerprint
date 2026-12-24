//! TOML is parsed one complete statement at a time. The native TOML parser
//! handles value syntax; the table ledger handles cross-statement definitions.
use super::{
    invalid,
    nodes::{array, boolean, object, open, string},
};
use crate::cancel::{self, CancellationToken};
use crate::{
    index_pipeline::Pipeline,
    structural::{Kind, Node, Specification},
    structural_index::{Index, Parent},
};
use std::{
    collections::BTreeMap,
    io::{self, BufRead},
};
use toml::Value;

pub(super) fn parse(
    mut reader: impl BufRead,
    spec: Specification,
    threshold: Option<usize>,
    workers: usize,
    token: Option<&CancellationToken>,
) -> io::Result<Index> {
    let mut state = TableLedger {
        pipeline: Pipeline::new(spec, threshold, workers, token),
        spec,
        tables: Vec::new(),
        close: Vec::new(),
        token: token.cloned(),
    };
    let root = state.table(None, 0, "", Definition::Explicit)?;
    let mut current = root;
    let mut lexer = Statement::default();
    let mut line = String::new();
    let mut statement = String::new();
    let mut first = true;
    loop {
        cancel::check(token)?;
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        let text = if first {
            first = false;
            line.strip_prefix('\u{feff}').unwrap_or(&line)
        } else {
            &line
        };
        statement.push_str(text);
        if !lexer.line(text)? {
            continue;
        }
        let text = statement.trim_start_matches([' ', '\t', '\r', '\n']);
        if !text.is_empty() && !text.starts_with('#') {
            cancel::check(token)?;
            let parsed: toml::Table = toml::from_str(text).map_err(invalid)?;
            if text.starts_with('[') {
                let (path, array) = header_path(&parsed)?;
                current = state.header(root, &path, array)?;
            } else {
                let equals =
                    assignment_equals(text).ok_or_else(|| invalid("missing TOML assignment"))?;
                let key: toml::Table =
                    toml::from_str(&format!("{}=0", &text[..equals])).map_err(invalid)?;
                let (path, _) = assignment_path(&key)?;
                let value = lookup(&parsed, &path)?;
                state.assignment(current, &path, value)?;
            }
        }
        statement.clear();
        lexer = Statement::default();
    }
    if !statement.trim_matches([' ', '\t', '\r', '\n']).is_empty() {
        return Err(invalid("incomplete TOML statement"));
    }
    for close in state.close.into_iter().rev() {
        state.pipeline.close(
            close.node.id,
            close.node.kind,
            close.parent,
            close.ordinal,
            &close.identity,
        )?;
    }
    state.pipeline.finish()
}

#[derive(Default)]
struct Statement {
    quote: Option<(u8, bool)>,
    brackets: usize,
    braces: usize,
}
impl Statement {
    fn line(&mut self, text: &str) -> io::Result<bool> {
        let bytes = text.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            let byte = bytes[index];
            if let Some((quote, multiline)) = self.quote {
                if quote == b'"' && byte == b'\\' {
                    index = (index + 2).min(bytes.len());
                    continue;
                }
                if byte == quote {
                    let count = bytes[index..]
                        .iter()
                        .take_while(|&&byte| byte == quote)
                        .count();
                    if multiline {
                        if count >= 3 {
                            self.quote = None;
                        }
                        index += count;
                    } else {
                        self.quote = None;
                        index += 1;
                    }
                    continue;
                }
                if byte == b'\n' && !multiline {
                    return Err(invalid("unterminated TOML string"));
                }
            } else {
                match byte {
                    b'#' => break,
                    b'"' | b'\'' => {
                        let multiline = bytes[index..].starts_with(&[byte; 3]);
                        self.quote = Some((byte, multiline));
                        index += if multiline { 3 } else { 1 };
                        continue;
                    }
                    b'[' => self.brackets += 1,
                    b']' => {
                        self.brackets = self
                            .brackets
                            .checked_sub(1)
                            .ok_or_else(|| invalid("unmatched TOML bracket"))?;
                    }
                    b'{' => self.braces += 1,
                    b'}' => {
                        self.braces = self
                            .braces
                            .checked_sub(1)
                            .ok_or_else(|| invalid("unmatched TOML brace"))?;
                    }
                    _ => {}
                }
            }
            index += 1;
        }
        Ok(self.quote.is_none() && self.brackets == 0 && self.braces == 0)
    }
}

fn assignment_equals(text: &str) -> Option<usize> {
    let mut quote = None;
    let mut escaped = false;
    for (index, byte) in text.bytes().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        match quote {
            Some(b'"') if byte == b'\\' => escaped = true,
            Some(marker) if marker == byte => quote = None,
            None if matches!(byte, b'"' | b'\'') => quote = Some(byte),
            None if byte == b'=' => return Some(index),
            _ => {}
        }
    }
    None
}

fn single(table: &toml::Table) -> io::Result<(&str, &Value)> {
    if table.len() != 1 {
        return Err(invalid("expected one TOML statement"));
    }
    let (key, value) = table
        .iter()
        .next()
        .ok_or_else(|| invalid("empty TOML statement"))?;
    Ok((key, value))
}

fn header_path(table: &toml::Table) -> io::Result<(Vec<String>, bool)> {
    let mut path = Vec::new();
    let mut current = table;
    loop {
        let (key, value) = single(current)?;
        path.push(key.to_owned());
        match value {
            Value::Table(table) if table.is_empty() => return Ok((path, false)),
            Value::Table(table) => current = table,
            Value::Array(values)
                if values.len() == 1 && values[0].as_table().is_some_and(toml::Table::is_empty) =>
            {
                return Ok((path, true));
            }
            _ => return Err(invalid("invalid TOML table header")),
        }
    }
}

fn assignment_path(table: &toml::Table) -> io::Result<(Vec<String>, &Value)> {
    let mut path = Vec::new();
    let mut current = table;
    loop {
        let (key, value) = single(current)?;
        path.push(key.to_owned());
        if let Value::Table(table) = value {
            current = table;
        } else {
            return Ok((path, value));
        }
    }
}
fn lookup<'a>(table: &'a toml::Table, path: &[String]) -> io::Result<&'a Value> {
    let (last, prefix) = path
        .split_last()
        .ok_or_else(|| invalid("missing TOML key"))?;
    let mut table = table;
    for key in prefix {
        table = table
            .get(key)
            .and_then(Value::as_table)
            .ok_or_else(|| invalid("invalid TOML dotted key"))?;
    }
    table.get(last).ok_or_else(|| invalid("missing TOML value"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Definition {
    Implicit,
    Explicit,
    Dotted,
    ArrayElement,
}
#[derive(Clone, Copy)]
enum Entry {
    Table(usize),
    Array {
        parent: Parent,
        latest: usize,
        count: usize,
    },
}
struct Table {
    object: Parent,
    definition: Definition,
    children: BTreeMap<String, Entry>,
    count: usize,
}
struct Close {
    node: Parent,
    parent: Option<Parent>,
    ordinal: usize,
    identity: String,
}
struct TableLedger {
    pipeline: Pipeline,
    spec: Specification,
    tables: Vec<Table>,
    close: Vec<Close>,
    token: Option<CancellationToken>,
}
impl TableLedger {
    fn open(
        &mut self,
        parent: Option<Parent>,
        ordinal: usize,
        identity: &str,
        kind: Kind,
    ) -> io::Result<Parent> {
        let node = open(&mut self.pipeline, parent, ordinal, identity, kind)?;
        self.close.push(Close {
            node,
            parent,
            ordinal,
            identity: identity.to_owned(),
        });
        Ok(node)
    }
    fn tagged(
        &mut self,
        parent: Option<Parent>,
        ordinal: usize,
        identity: &str,
        tag: &str,
        kind: Kind,
    ) -> io::Result<Parent> {
        let node = self.open(parent, ordinal, identity, Kind::Array)?;
        self.pipeline.push(node, 0, string(self.spec, "0", tag))?;
        self.open(Some(node), 1, "1", kind)
    }
    fn table(
        &mut self,
        parent: Option<Parent>,
        ordinal: usize,
        identity: &str,
        definition: Definition,
    ) -> io::Result<usize> {
        let object = self.tagged(parent, ordinal, identity, "table", Kind::Object)?;
        let index = self.tables.len();
        self.tables.push(Table {
            object,
            definition,
            children: BTreeMap::new(),
            count: 0,
        });
        Ok(index)
    }
    fn next(&mut self, index: usize) -> (Parent, usize) {
        let table = &mut self.tables[index];
        let ordinal = table.count;
        table.count += 1;
        (table.object, ordinal)
    }
    fn descend(&mut self, table: usize, key: &str, dotted: bool) -> io::Result<usize> {
        if let Some(entry) = self.tables[table].children.get(key).copied() {
            return match entry {
                Entry::Table(index)
                    if !dotted || self.tables[index].definition == Definition::Dotted =>
                {
                    Ok(index)
                }
                Entry::Array { latest, .. } if !dotted => Ok(latest),
                _ => Err(invalid("TOML dotted key redefines a table")),
            };
        }
        let (parent, ordinal) = self.next(table);
        let definition = if dotted {
            Definition::Dotted
        } else {
            Definition::Implicit
        };
        let index = self.table(Some(parent), ordinal, key, definition)?;
        self.tables[table]
            .children
            .insert(key.into(), Entry::Table(index));
        Ok(index)
    }
    fn header(&mut self, mut table: usize, path: &[String], is_array: bool) -> io::Result<usize> {
        let (key, prefix) = path
            .split_last()
            .ok_or_else(|| invalid("missing TOML header key"))?;
        for key in prefix {
            table = self.descend(table, key, false)?;
        }
        let existing = self.tables[table].children.get(key).copied();
        if is_array {
            let (parent, count) = match existing {
                Some(Entry::Array { parent, count, .. }) => (parent, count),
                Some(Entry::Table(_)) => {
                    return Err(invalid("TOML array of tables redefines a table"));
                }
                None => {
                    let (parent, ordinal) = self.next(table);
                    (
                        self.tagged(Some(parent), ordinal, key, "array", Kind::Array)?,
                        0,
                    )
                }
            };
            let latest = self.table(
                Some(parent),
                count,
                &count.to_string(),
                Definition::ArrayElement,
            )?;
            self.tables[table].children.insert(
                key.clone(),
                Entry::Array {
                    parent,
                    latest,
                    count: count + 1,
                },
            );
            Ok(latest)
        } else {
            match existing {
                Some(Entry::Table(index))
                    if self.tables[index].definition == Definition::Implicit =>
                {
                    self.tables[index].definition = Definition::Explicit;
                    Ok(index)
                }
                Some(_) => Err(invalid("duplicate TOML table definition")),
                None => {
                    let (parent, ordinal) = self.next(table);
                    let index = self.table(Some(parent), ordinal, key, Definition::Explicit)?;
                    self.tables[table]
                        .children
                        .insert(key.clone(), Entry::Table(index));
                    Ok(index)
                }
            }
        }
    }
    fn assignment(&mut self, mut table: usize, path: &[String], value: &Value) -> io::Result<()> {
        let (key, prefix) = path
            .split_last()
            .ok_or_else(|| invalid("missing TOML assignment key"))?;
        for key in prefix {
            table = self.descend(table, key, true)?;
        }
        let (parent, ordinal) = self.next(table);
        let value = native_value(self.spec, key, value, self.token.as_ref())?;
        self.pipeline.push(parent, ordinal, value)
    }
}

fn native_value(
    spec: Specification,
    identity: &str,
    value: &Value,
    token: Option<&CancellationToken>,
) -> io::Result<Node> {
    cancel::check(token)?;
    let (tag, value) = match value {
        Value::String(value) => ("string", string(spec, "", value)),
        Value::Boolean(value) => ("boolean", boolean(spec, "", *value)),
        Value::Integer(value) => ("integer", string(spec, "", &value.to_string())),
        Value::Float(value) => ("float", string(spec, "", &value.to_bits().to_string())),
        Value::Datetime(value) => ("datetime", string(spec, "", &value.to_string())),
        Value::Array(values) => {
            let mut children = Vec::with_capacity(values.len());
            for value in values {
                children.push(native_value(spec, "", value, token)?);
            }
            ("array", array(spec, "", children))
        }
        Value::Table(values) => {
            let mut children = Vec::with_capacity(values.len());
            for (key, value) in values {
                children.push(native_value(spec, key, value, token)?);
            }
            ("table", object(spec, "", children))
        }
    };
    Ok(array(spec, identity, vec![string(spec, "", tag), value]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::structural::{Format, Mode};

    #[test]
    fn statements_match_the_native_document_parser() {
        let spec = Specification::new(Format::Toml, Mode::Structural);
        for text in [
            "[a.b]\nx=1\n[a]\ny=2\n",
            "a.b.c=1\na.b.d=2\n[a.b.e]\nf=3\n",
            "[[a]]\nx=1\n[a.child]\ny=2\n[[a]]\nx=3\n[a.child]\ny=4\n",
            "[[a.b]]\nx=1\n[[a.b]]\nx=2\n[a]\ny=3\n",
            "[\"a.b\".c]\n'd.e'= { x=1, y=[2,3] }\n",
            "a=\"\"\"\nhello \\\n world\n\"\"\"\n",
            "a='''one\ntwo'''\nb=1979-05-27T07:32:00Z\n",
            "a.b=1\n[a]\n",
            "[a.b]\n[a]\nb.c=1\n",
            "a={b=1}\na.c=2\n",
            "[[a]]\n[a]\n",
            "[a]\n[[a]]\n",
            "a=[1]\n[[a]]\n",
            "[a.b]\n[a]\n[a.b]\n",
        ] {
            let reference = toml::from_str::<Value>(text);
            let streaming = parse(text.as_bytes(), spec, Some(0), 2, None);
            assert_eq!(reference.is_ok(), streaming.is_ok(), "{text:?}");
            if let (Ok(reference), Ok(streaming)) = (reference, streaming) {
                let root = streaming.complete().unwrap().into_manifest().unwrap().root;
                assert_eq!(
                    root,
                    native_value(spec, "", &reference, None).unwrap(),
                    "{text:?}"
                );
            }
        }
    }
}
