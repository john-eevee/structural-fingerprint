use super::{
    invalid,
    nodes::{array, boolean, null, object, open, optional_string, string, string_array},
};
use crate::{
    cancel::{self, CancellationToken},
    index_pipeline::Pipeline,
    structural::{Kind, Node, Specification, leaf},
    structural_index::Index,
};
use gb_io::seq::{GapLength, Location, Seq, Topology};
use std::io::{self, Read};

pub(super) fn genbank(
    reader: impl Read,
    spec: Specification,
    threshold: Option<usize>,
    workers: usize,
    token: Option<&CancellationToken>,
) -> io::Result<Index> {
    let mut pipeline = Pipeline::new(spec, threshold, workers, token);
    let root = open(&mut pipeline, None, 0, "", Kind::Array)?;
    let mut count = 0;
    for record in gb_io::reader::SeqReader::new(reader) {
        cancel::check(token)?;
        let record = match record {
            Ok(record) => record,
            Err(error) => {
                cancel::check(token)?;
                return Err(invalid(error.to_string()));
            }
        };
        let digest = blake3::hash(&record.seq).to_hex();
        let node = object(
            spec,
            count.to_string(),
            vec![
                metadata(spec, &record),
                string(spec, "sequence_blake3", digest.as_str()),
            ],
        );
        pipeline.push(root, count, node)?;
        count += 1;
    }
    if count == 0 {
        return Err(invalid("no GenBank records"));
    }
    pipeline.close(root.id, root.kind, None, 0, "")?;
    pipeline.finish()
}

fn number(spec: Specification, identity: &str, value: impl ToString + Copy) -> Node {
    let value = value.to_string();
    let mut node = leaf(spec, Kind::Number, &[value.as_bytes()]);
    node.identity = identity.into();
    node
}

#[allow(clippy::too_many_lines)] // Every native GenBank metadata field is represented.
fn metadata(spec: Specification, record: &Seq) -> Node {
    let date = record.date.as_ref().map_or_else(
        || null(spec, "date"),
        |date| {
            object(
                spec,
                "date",
                vec![
                    number(spec, "year", date.year()),
                    number(spec, "month", date.month()),
                    number(spec, "day", date.day()),
                ],
            )
        },
    );
    let source = record.source.as_ref().map_or_else(
        || null(spec, "source"),
        |source| {
            object(
                spec,
                "source",
                vec![
                    string(spec, "source", &source.source),
                    optional_string(spec, "organism", source.organism.as_deref()),
                ],
            )
        },
    );
    let references = array(
        spec,
        "references",
        record
            .references
            .iter()
            .map(|reference| {
                object(
                    spec,
                    "",
                    vec![
                        string(spec, "description", &reference.description),
                        optional_string(spec, "authors", reference.authors.as_deref()),
                        optional_string(spec, "consortium", reference.consortium.as_deref()),
                        string(spec, "title", &reference.title),
                        optional_string(spec, "journal", reference.journal.as_deref()),
                        optional_string(spec, "pubmed", reference.pubmed.as_deref()),
                        optional_string(spec, "remark", reference.remark.as_deref()),
                    ],
                )
            })
            .collect(),
    );
    let features = array(
        spec,
        "features",
        record
            .features
            .iter()
            .map(|feature| {
                object(
                    spec,
                    "",
                    vec![
                        string(spec, "kind", &feature.kind),
                        location(spec, "location", &feature.location),
                        array(
                            spec,
                            "qualifiers",
                            feature
                                .qualifiers
                                .iter()
                                .map(|(key, value)| {
                                    array(
                                        spec,
                                        "",
                                        vec![
                                            string(spec, "", key),
                                            optional_string(spec, "", value.as_deref()),
                                        ],
                                    )
                                })
                                .collect(),
                        ),
                    ],
                )
            })
            .collect(),
    );
    object(
        spec,
        "metadata",
        vec![
            optional_string(spec, "name", record.name.as_deref()),
            string(
                spec,
                "topology",
                match record.topology {
                    Topology::Linear => "Linear",
                    Topology::Circular => "Circular",
                },
            ),
            date,
            record
                .len
                .map_or_else(|| null(spec, "len"), |len| number(spec, "len", len)),
            optional_string(spec, "molecule_type", record.molecule_type.as_deref()),
            string(spec, "division", &record.division),
            optional_string(spec, "definition", record.definition.as_deref()),
            optional_string(spec, "accession", record.accession.as_deref()),
            optional_string(spec, "version", record.version.as_deref()),
            source,
            optional_string(spec, "dblink", record.dblink.as_deref()),
            optional_string(spec, "keywords", record.keywords.as_deref()),
            references,
            string_array(spec, "comments", record.comments.iter().map(String::as_str)),
            array(spec, "seq", Vec::new()),
            record.contig.as_ref().map_or_else(
                || null(spec, "contig"),
                |value| location(spec, "contig", value),
            ),
            features,
        ],
    )
}

fn location(spec: Specification, identity: &str, value: &Location) -> Node {
    let variant = match value {
        Location::Range((start, before), (end, after)) => array(
            spec,
            "Range",
            vec![
                array(
                    spec,
                    "",
                    vec![number(spec, "", start), boolean(spec, "", before.0)],
                ),
                array(
                    spec,
                    "",
                    vec![number(spec, "", end), boolean(spec, "", after.0)],
                ),
            ],
        ),
        Location::Between(start, end) => array(
            spec,
            "Between",
            vec![number(spec, "", start), number(spec, "", end)],
        ),
        Location::Complement(value) => location(spec, "Complement", value),
        Location::Join(values)
        | Location::Order(values)
        | Location::Bond(values)
        | Location::OneOf(values) => {
            let kind = match value {
                Location::Join(_) => "Join",
                Location::Order(_) => "Order",
                Location::Bond(_) => "Bond",
                _ => "OneOf",
            };
            array(
                spec,
                kind,
                values
                    .iter()
                    .map(|value| location(spec, "", value))
                    .collect(),
            )
        }
        Location::External(name, value) => array(
            spec,
            "External",
            vec![
                string(spec, "", name),
                value
                    .as_ref()
                    .map_or_else(|| null(spec, ""), |value| location(spec, "", value)),
            ],
        ),
        Location::Gap(length) => match length {
            GapLength::Known(length) => object(spec, "Gap", vec![number(spec, "Known", length)]),
            GapLength::Unknown => string(spec, "Gap", "Unknown"),
            GapLength::Unk100 => string(spec, "Gap", "Unk100"),
        },
    };
    object(spec, identity, vec![variant])
}
