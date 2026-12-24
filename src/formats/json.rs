use crate::cancel::{self, CancellationToken};
use crate::index_pipeline::Pipeline;
use crate::structural::{Kind, Node, Specification, leaf};
use crate::structural_index::{Id, Index, Parent};
use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use std::{
    fmt,
    io::{self, BufRead, Read},
};

struct Seed<'a> {
    spec: Specification,
    pipeline: &'a mut Pipeline,
    failure: &'a mut Option<io::Error>,
    parent: Option<Parent>,
    ordinal: usize,
    identity: String,
}

impl<'de> DeserializeSeed<'de> for Seed<'_> {
    type Value = ();
    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Seed<'_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }
    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        self.scalar(Kind::Null, &[])
    }
    fn visit_bool<E: de::Error>(self, value: bool) -> Result<(), E> {
        self.scalar(Kind::Boolean, &[&[u8::from(value)]])
    }
    fn visit_str<E: de::Error>(self, value: &str) -> Result<(), E> {
        self.scalar(Kind::String, &[value.as_bytes()])
    }
    fn visit_i64<E: de::Error>(self, value: i64) -> Result<(), E> {
        self.number(value)
    }
    fn visit_u64<E: de::Error>(self, value: u64) -> Result<(), E> {
        self.number(value)
    }
    fn visit_f64<E: de::Error>(self, value: f64) -> Result<(), E> {
        self.number(value)
    }
    fn visit_seq<A: SeqAccess<'de>>(mut self, mut seq: A) -> Result<(), A::Error> {
        let id = self.start(Kind::Array)?;
        let mut ordinal = 0;
        while seq
            .next_element_seed(self.child(
                Parent {
                    id,
                    kind: Kind::Array,
                },
                ordinal,
                ordinal.to_string(),
            ))?
            .is_some()
        {
            self.pipeline
                .check()
                .map_err(|err| index_error(self.failure, err))?;
            ordinal += 1;
        }
        self.finish(id, Kind::Array)
    }
    fn visit_map<A: MapAccess<'de>>(mut self, mut map: A) -> Result<(), A::Error> {
        let id = self.start(Kind::Object)?;
        let mut ordinal = 0;
        while let Some(key) = map.next_key::<String>()? {
            self.pipeline
                .check()
                .map_err(|err| index_error(self.failure, err))?;
            map.next_value_seed(self.child(
                Parent {
                    id,
                    kind: Kind::Object,
                },
                ordinal,
                key,
            ))?;
            ordinal += 1;
        }
        self.finish(id, Kind::Object)
    }
}

fn index_error<E: de::Error>(failure: &mut Option<io::Error>, err: io::Error) -> E {
    let error = E::custom(&err);
    if err.kind() != io::ErrorKind::InvalidData {
        *failure = Some(err);
    }
    error
}

impl Seed<'_> {
    fn child(&mut self, parent: Parent, ordinal: usize, identity: String) -> Seed<'_> {
        Seed {
            spec: self.spec,
            pipeline: self.pipeline,
            failure: self.failure,
            parent: Some(parent),
            ordinal,
            identity,
        }
    }

    fn start<E: de::Error>(&mut self, kind: Kind) -> Result<Id, E> {
        let node = Node {
            identity: self.identity.clone(),
            kind,
            digest: Vec::new(),
            children: Vec::new(),
        };
        self.pipeline
            .open(self.parent, self.ordinal, node)
            .map_err(|err| index_error(self.failure, err))
    }

    fn finish<E: de::Error>(self, id: Id, kind: Kind) -> Result<(), E> {
        self.pipeline
            .close(id, kind, self.parent, self.ordinal, &self.identity)
            .map_err(|err| index_error(self.failure, err))
    }

    fn scalar<E: de::Error>(self, kind: Kind, fields: &[&[u8]]) -> Result<(), E> {
        let mut node = leaf(self.spec, kind, fields);
        node.identity = self.identity;
        let result = match self.parent {
            Some(parent) => self.pipeline.push(parent, self.ordinal, node),
            None => self.pipeline.open(None, self.ordinal, node).map(|_| ()),
        };
        result.map_err(|err| index_error(self.failure, err))?;
        Ok(())
    }

    fn number<E: de::Error, N: serde::Serialize>(self, value: N) -> Result<(), E> {
        let encoded = serde_json_canonicalizer::to_vec(&value).map_err(de::Error::custom)?;
        self.scalar(Kind::Number, &[&encoded])
    }
}

pub(crate) fn parse(
    reader: impl Read,
    spec: Specification,
    threshold: Option<usize>,
    workers: usize,
    token: Option<&CancellationToken>,
) -> Result<Index, serde_json::Error> {
    let mut deserializer = serde_json::Deserializer::from_reader(reader);
    let mut pipeline = Pipeline::new(spec, threshold, workers, token);
    let mut failure = None;
    let result = Seed {
        spec,
        pipeline: &mut pipeline,
        failure: &mut failure,
        parent: None,
        ordinal: 0,
        identity: String::new(),
    }
    .deserialize(&mut deserializer);
    if let Some(err) = failure {
        return Err(serde_json::Error::io(err));
    }
    result?;
    deserializer.end()?;
    pipeline.finish().map_err(serde_json::Error::io)
}

/// Parse one JSON value per line without constructing an intermediate array.
pub(crate) fn parse_lines(
    reader: impl BufRead,
    spec: Specification,
    threshold: Option<usize>,
    workers: usize,
    token: Option<&CancellationToken>,
) -> io::Result<Index> {
    let mut pipeline = Pipeline::new(spec, threshold, workers, token);
    let root = pipeline.open(
        None,
        0,
        Node {
            identity: String::new(),
            kind: Kind::Array,
            digest: Vec::new(),
            children: Vec::new(),
        },
    )?;
    let parent = Parent {
        id: root,
        kind: Kind::Array,
    };
    for (ordinal, line) in reader.lines().enumerate() {
        cancel::check(token)?;
        let line = line?;
        let mut failure = None;
        let mut deserializer = serde_json::Deserializer::from_str(&line);
        let result = Seed {
            spec,
            pipeline: &mut pipeline,
            failure: &mut failure,
            parent: Some(parent),
            ordinal,
            identity: ordinal.to_string(),
        }
        .deserialize(&mut deserializer);
        if let Some(err) = failure {
            return Err(err);
        }
        result?;
        deserializer.end()?;
    }
    pipeline.close(root, Kind::Array, None, 0, "")?;
    pipeline.finish()
}
