use super::{
    invalid,
    nodes::{object, open, string, string_array},
};
use crate::{
    cancel::{self, CancellationToken},
    index_pipeline::Pipeline,
    structural::{Format, Kind, Specification},
    structural_index::{Index, Parent},
};
use quick_xml::{
    NsReader, XmlVersion,
    events::{Event, attributes::Attribute},
    name::{QName, ResolveResult},
};
use std::{
    borrow::Cow,
    collections::BTreeSet,
    io::{self, BufRead},
};

struct Element {
    node: Parent,
    parent: Option<Parent>,
    ordinal: usize,
    identity: String,
    children: Parent,
    count: usize,
    text: String,
}

impl Element {
    fn flush_text(&mut self, pipeline: &mut Pipeline, spec: Specification) -> io::Result<()> {
        if !self.text.is_empty() {
            pipeline.push(
                self.children,
                self.count,
                string_array(spec, self.count.to_string(), ["text", &self.text]),
            )?;
            self.count += 1;
            self.text.clear();
        }
        Ok(())
    }
}

fn name_start(character: char) -> bool {
    matches!(character, 'A'..='Z' | '_' | 'a'..='z' | '\u{c0}'..='\u{d6}' | '\u{d8}'..='\u{f6}' | '\u{f8}'..='\u{2ff}' | '\u{370}'..='\u{37d}' | '\u{37f}'..='\u{1fff}' | '\u{200c}'..='\u{200d}' | '\u{2070}'..='\u{218f}' | '\u{2c00}'..='\u{2fef}' | '\u{3001}'..='\u{d7ff}' | '\u{f900}'..='\u{fdcf}' | '\u{fdf0}'..='\u{fffd}' | '\u{10000}'..='\u{effff}')
}
fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(name_start) && chars.all(|character| name_start(character) || matches!(character, '-' | '.' | '0'..='9' | '\u{b7}' | '\u{300}'..='\u{36f}' | '\u{203f}'..='\u{2040}'))
}
fn valid_qname(name: QName<'_>) -> io::Result<()> {
    let text = std::str::from_utf8(name.as_ref()).map_err(invalid)?;
    let valid = text.split_once(':').map_or_else(
        || valid_name(text),
        |(prefix, local)| valid_name(prefix) && valid_name(local),
    );
    if !valid {
        return Err(invalid("invalid XML qualified name"));
    }
    Ok(())
}
fn xml_character(character: char) -> bool {
    matches!(character, '\t' | '\n' | '\r' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')
}
fn validate_text(text: &str) -> io::Result<()> {
    if !text.chars().all(xml_character) {
        return Err(invalid("invalid XML character"));
    }
    Ok(())
}

fn expanded(namespace: &ResolveResult<'_>, local: &[u8]) -> io::Result<String> {
    let local = std::str::from_utf8(local).map_err(invalid)?;
    if !valid_name(local) {
        return Err(invalid("invalid XML name"));
    }
    match namespace {
        ResolveResult::Unbound => Ok(local.to_owned()),
        ResolveResult::Bound(namespace) => {
            let attribute = Attribute {
                key: QName(b"xmlns"),
                value: Cow::Borrowed(namespace.as_ref()),
            };
            let namespace = attribute
                .normalized_value(XmlVersion::Implicit1_0)
                .map_err(invalid)?;
            validate_text(&namespace)?;
            Ok(format!("{{{namespace}}}{local}"))
        }
        ResolveResult::Unknown(_) => Err(invalid("unknown XML namespace prefix")),
    }
}

#[allow(clippy::too_many_lines)] // Event dispatch keeps XML nesting and content handling together.
pub(super) fn parse(
    input: impl BufRead,
    spec: Specification,
    threshold: Option<usize>,
    workers: usize,
    token: Option<&CancellationToken>,
) -> io::Result<Index> {
    let mut reader = NsReader::from_reader(input);
    reader.config_mut().expand_empty_elements = true;
    reader.config_mut().check_comments = true;
    let mut pipeline = Pipeline::new(spec, threshold, workers, token);
    let mut stack: Vec<Element> = Vec::new();
    let mut buffer = Vec::new();
    let mut seen_root = false;
    let mut seen_content = false;
    loop {
        cancel::check(token)?;
        let event = reader.read_event_into(&mut buffer).map_err(invalid)?;
        match event {
            Event::Start(start) => {
                if stack.len() >= 39 {
                    return Err(invalid("XML nesting limit exceeded"));
                }
                let (parent, ordinal, identity) = if let Some(parent) = stack.last_mut() {
                    parent.flush_text(&mut pipeline, spec)?;
                    let ordinal = parent.count;
                    parent.count += 1;
                    (Some(parent.children), ordinal, ordinal.to_string())
                } else {
                    if seen_root {
                        return Err(invalid("multiple XML root elements"));
                    }
                    seen_root = true;
                    (None, 0, String::new())
                };
                seen_content = true;
                valid_qname(start.name())?;
                let (namespace, local) = reader.resolver().resolve_element(start.name());
                if parent.is_none()
                    && spec.format == Format::GraphMl
                    && local.as_ref() != b"graphml"
                {
                    return Err(invalid("GraphML root must be graphml"));
                }
                let name = expanded(&namespace, local.as_ref())?;
                let mut attributes = Vec::new();
                let mut names = BTreeSet::new();
                for attribute in start.attributes() {
                    let attribute = attribute.map_err(invalid)?;
                    valid_qname(attribute.key)?;
                    if attribute.value.contains(&b'<') {
                        return Err(invalid("unescaped XML attribute character"));
                    }
                    if attribute.key.as_ref() == b"xmlns"
                        || attribute.key.as_ref().starts_with(b"xmlns:")
                    {
                        continue;
                    }
                    let (namespace, local) = reader.resolver().resolve_attribute(attribute.key);
                    let name = expanded(&namespace, local.as_ref())?;
                    if !names.insert(name.clone()) {
                        return Err(invalid("duplicate XML attribute"));
                    }
                    let value = attribute
                        .decoded_and_normalized_value(XmlVersion::Implicit1_0, reader.decoder())
                        .map_err(invalid)?;
                    validate_text(&value)?;
                    attributes.push(string(spec, name, &value));
                }
                let node = open(&mut pipeline, parent, ordinal, &identity, Kind::Object)?;
                pipeline.push(node, 0, object(spec, "attributes", attributes))?;
                let children = open(&mut pipeline, Some(node), 1, "children", Kind::Array)?;
                pipeline.push(node, 2, string(spec, "name", &name))?;
                stack.push(Element {
                    node,
                    parent,
                    ordinal,
                    identity,
                    children,
                    count: 0,
                    text: String::new(),
                });
            }
            Event::End(_) => {
                let mut element = stack
                    .pop()
                    .ok_or_else(|| invalid("unexpected XML closing tag"))?;
                element.flush_text(&mut pipeline, spec)?;
                pipeline.close(
                    element.children.id,
                    Kind::Array,
                    Some(element.node),
                    1,
                    "children",
                )?;
                pipeline.close(
                    element.node.id,
                    Kind::Object,
                    element.parent,
                    element.ordinal,
                    &element.identity,
                )?;
            }
            Event::Text(text) => {
                let text = text.xml10_content().map_err(invalid)?;
                validate_text(&text)?;
                if text.contains("]]>") {
                    return Err(invalid("invalid XML text terminator"));
                }
                if let Some(element) = stack.last_mut() {
                    element.text.push_str(&text);
                } else if !text
                    .bytes()
                    .all(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r'))
                {
                    return Err(invalid("XML text outside root"));
                }
                if !text.is_empty() {
                    seen_content = true;
                }
            }
            Event::CData(text) => {
                let element = stack
                    .last_mut()
                    .ok_or_else(|| invalid("XML CDATA outside root"))?;
                let text = text.xml10_content().map_err(invalid)?;
                validate_text(&text)?;
                element.text.push_str(&text);
            }
            Event::GeneralRef(reference) => {
                let element = stack
                    .last_mut()
                    .ok_or_else(|| invalid("XML reference outside root"))?;
                if let Some(character) = reference.resolve_char_ref().map_err(invalid)? {
                    if !xml_character(character) {
                        return Err(invalid("invalid XML character reference"));
                    }
                    element.text.push(character);
                } else {
                    let reference = reference.decode().map_err(invalid)?;
                    let character = match reference.as_ref() {
                        "lt" => '<',
                        "gt" => '>',
                        "amp" => '&',
                        "apos" => '\'',
                        "quot" => '"',
                        _ => return Err(invalid("unknown XML entity")),
                    };
                    element.text.push(character);
                }
            }
            Event::Decl(decl) => {
                if seen_content {
                    return Err(invalid("misplaced XML declaration"));
                }
                if !matches!(decl.version().map_err(invalid)?.as_ref(), b"1.0" | b"1.1") {
                    return Err(invalid("unsupported XML version"));
                }
                seen_content = true;
            }
            Event::Comment(_) | Event::PI(_) => {
                seen_content = true;
            }
            Event::DocType(_) => return Err(invalid("XML DTDs are unsupported")),
            Event::Empty(_) => return Err(invalid("unexpected XML empty-tag event")),
            Event::Eof => break,
        }
        buffer.clear();
    }
    if !seen_root || !stack.is_empty() {
        return Err(invalid("missing or incomplete XML root"));
    }
    pipeline.finish()
}
