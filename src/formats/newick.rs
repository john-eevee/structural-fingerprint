use super::{
    invalid,
    nodes::{open, optional_string, string_array},
};
use crate::{
    cancel::{self, CancellationToken},
    index_pipeline::Pipeline,
    structural::{Kind, Specification},
    structural_index::{Index, Parent},
};
use std::io::{self, BufRead};

pub(super) fn parse(
    reader: impl BufRead,
    spec: Specification,
    threshold: Option<usize>,
    workers: usize,
    token: Option<&CancellationToken>,
) -> io::Result<Index> {
    let mut pipeline = Pipeline::new(spec, threshold, workers, token);
    let root = open(&mut pipeline, None, 0, "", Kind::Array)?;
    let mut parser = Parser {
        reader,
        lookahead: None,
        spec,
        pipeline: &mut pipeline,
    };
    let mut count = 0;
    parser.whitespace()?;
    while parser.peek()?.is_some() {
        cancel::check(token)?;
        parser.subtree(root, count, 0)?;
        if parser.take()? != Some(';') {
            return Err(invalid("missing Newick terminator"));
        }
        count += 1;
        parser.whitespace()?;
    }
    if count == 0 {
        return Err(invalid("empty Newick input"));
    }
    pipeline.close(root.id, root.kind, None, 0, "")?;
    pipeline.finish()
}

struct Parser<'a, R> {
    reader: R,
    lookahead: Option<char>,
    spec: Specification,
    pipeline: &'a mut Pipeline,
}

impl<R: BufRead> Parser<'_, R> {
    fn peek(&mut self) -> io::Result<Option<char>> {
        if self.lookahead.is_none() {
            let prefix = self.reader.fill_buf()?;
            let Some(&first) = prefix.first() else {
                return Ok(None);
            };
            let width = match first {
                0..=0x7f => 1,
                0xc2..=0xdf => 2,
                0xe0..=0xef => 3,
                0xf0..=0xf4 => 4,
                _ => return Err(invalid("invalid UTF-8 in Newick input")),
            };
            let mut bytes = [0; 4];
            self.reader.read_exact(&mut bytes[..width])?;
            self.lookahead = std::str::from_utf8(&bytes[..width])
                .map_err(invalid)?
                .chars()
                .next();
        }
        Ok(self.lookahead)
    }

    fn take(&mut self) -> io::Result<Option<char>> {
        self.peek()?;
        Ok(self.lookahead.take())
    }

    fn whitespace(&mut self) -> io::Result<()> {
        while self.peek()?.is_some_and(char::is_whitespace) {
            self.take()?;
        }
        Ok(())
    }

    fn label(&mut self) -> io::Result<Option<String>> {
        self.whitespace()?;
        let mut label = String::new();
        if self.peek()? == Some('\'') {
            self.take()?;
            loop {
                match self.take()? {
                    Some('\'') if self.peek()? == Some('\'') => {
                        self.take()?;
                        label.push('\'');
                    }
                    Some('\'') => return Ok(Some(label)),
                    Some(character) => label.push(character),
                    None => return Err(invalid("unterminated Newick label")),
                }
            }
        }
        while let Some(character) = self.peek()? {
            if character.is_whitespace() || "(),:;[]".contains(character) {
                break;
            }
            self.take()?;
            label.push(character);
        }
        Ok((!label.is_empty()).then_some(label))
    }

    fn comments(&mut self, comments: &mut Vec<String>) -> io::Result<()> {
        self.whitespace()?;
        while self.peek()? == Some('[') {
            self.take()?;
            let mut comment = String::new();
            loop {
                match self.take()? {
                    Some(']') => break,
                    Some(character) => comment.push(character),
                    None => return Err(invalid("unterminated Newick comment")),
                }
            }
            comments.push(comment);
            self.whitespace()?;
        }
        Ok(())
    }

    fn subtree(&mut self, parent: Parent, ordinal: usize, depth: usize) -> io::Result<()> {
        self.pipeline.check()?;
        if depth > 128 {
            return Err(invalid("Newick nesting limit exceeded"));
        }
        let identity = ordinal.to_string();
        let node = open(
            self.pipeline,
            Some(parent),
            ordinal,
            &identity,
            Kind::Object,
        )?;
        let children = open(self.pipeline, Some(node), 0, "children", Kind::Array)?;
        let mut comments = Vec::new();
        self.comments(&mut comments)?;
        let mut count = 0;
        if self.peek()? == Some('(') {
            self.take()?;
            loop {
                self.subtree(children, count, depth + 1)?;
                count += 1;
                self.whitespace()?;
                match self.take()? {
                    Some(',') => {}
                    Some(')') => break,
                    _ => return Err(invalid("expected comma or closing parenthesis")),
                }
            }
        }
        let label = self.label()?;
        if count == 0 && label.is_none() {
            return Err(invalid("missing Newick leaf label"));
        }
        self.comments(&mut comments)?;
        let length = if self.peek()? == Some(':') {
            self.take()?;
            let value = self
                .label()?
                .ok_or_else(|| invalid("missing branch length"))?;
            let number: f64 = value.parse().map_err(invalid)?;
            if !number.is_finite() {
                return Err(invalid("non-finite branch length"));
            }
            Some(number.to_bits().to_string())
        } else {
            None
        };
        self.comments(&mut comments)?;
        self.pipeline
            .close(children.id, children.kind, Some(node), 0, "children")?;
        self.pipeline.push(
            node,
            1,
            string_array(self.spec, "comments", comments.iter().map(String::as_str)),
        )?;
        for (index, identity, value) in [(2, "label", label), (3, "length_bits", length)] {
            let field = optional_string(self.spec, identity, value.as_deref());
            self.pipeline.push(node, index, field)?;
        }
        self.pipeline
            .close(node.id, node.kind, Some(parent), ordinal, &identity)
    }
}
