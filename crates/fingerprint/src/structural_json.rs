use crate::json_index::{Id, Index};
use crate::structural::{Kind, Node, Specification, leaf};
use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use std::{
    fmt,
    io::{self, Read},
};

struct Seed<'a> {
    spec: Specification,
    index: &'a mut Index,
    failure: &'a mut Option<io::Error>,
    parent: Option<Id>,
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
            .next_element_seed(self.child(id, ordinal, ordinal.to_string()))?
            .is_some()
        {
            ordinal += 1;
        }
        self.finish(id, Kind::Array)
    }
    fn visit_map<A: MapAccess<'de>>(mut self, mut map: A) -> Result<(), A::Error> {
        let id = self.start(Kind::Object)?;
        let mut ordinal = 0;
        while let Some(key) = map.next_key::<String>()? {
            map.next_value_seed(self.child(id, ordinal, key))?;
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
    fn child(&mut self, parent: Id, ordinal: usize, identity: String) -> Seed<'_> {
        Seed {
            spec: self.spec,
            index: self.index,
            failure: self.failure,
            parent: Some(parent),
            ordinal,
            identity,
        }
    }

    fn start<E: de::Error>(&mut self, kind: Kind) -> Result<Id, E> {
        let node = Node {
            identity: String::new(),
            kind,
            digest: Vec::new(),
            children: Vec::new(),
        };
        self.index
            .insert(self.parent, self.ordinal, self.identity.clone(), node)
            .map_err(|err| index_error(self.failure, err))
    }

    fn finish<E: de::Error>(self, id: Id, kind: Kind) -> Result<(), E> {
        self.index
            .finish_container(id, kind, self.parent, &self.identity)
            .map_err(|err| index_error(self.failure, err))
    }

    fn scalar<E: de::Error>(self, kind: Kind, fields: &[&[u8]]) -> Result<(), E> {
        let node = leaf(self.spec, kind, fields);
        self.index
            .insert(self.parent, self.ordinal, self.identity, node)
            .map_err(|err| index_error(self.failure, err))?;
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
) -> Result<Index, serde_json::Error> {
    let mut deserializer = serde_json::Deserializer::from_reader(reader);
    let mut index = Index::new(spec, threshold);
    let mut failure = None;
    let result = Seed {
        spec,
        index: &mut index,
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
    index.commit().map_err(serde_json::Error::io)?;
    Ok(index)
}
