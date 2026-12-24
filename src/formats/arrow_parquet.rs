use super::{
    invalid,
    nodes::{array, boolean, null, open, string},
};
use crate::{
    cancel::{self, CancellationToken},
    files::copy_cancellable,
    index_pipeline::Pipeline,
    structural::{Format, Kind, Node, Specification, leaf},
    structural_index::Index,
};
use arrow_array::{
    Array, MapArray, RecordBatchReader,
    cast::AsArray,
    types::{
        Float16Type, Float32Type, Float64Type, Int8Type, Int16Type, Int32Type, Int64Type,
        IntervalDayTimeType, IntervalMonthDayNanoType, UInt8Type, UInt16Type, UInt32Type,
        UInt64Type,
    },
};
use arrow_schema::{DataType, IntervalUnit, Schema};
use std::io::{self, BufRead, Cursor, Read, Seek};

pub(super) fn columnar(
    mut input: impl BufRead,
    spec: Specification,
    threshold: Option<usize>,
    workers: usize,
    token: Option<&CancellationToken>,
) -> io::Result<Index> {
    cancel::check(token)?;
    if spec.format == Format::Parquet {
        let file = seekable(input, token)?;
        let reader = parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder::try_new(file)
            .map_err(invalid)?
            .build()
            .map_err(invalid)?;
        return batches(reader, spec, threshold, workers, token);
    }
    let mut prefix = Vec::with_capacity(6);
    (&mut input).take(6).read_to_end(&mut prefix)?;
    cancel::check(token)?;
    let file = prefix == b"ARROW1";
    let reader = Cursor::new(prefix).chain(input);
    if file {
        let reader = arrow_ipc::reader::FileReader::try_new(seekable(reader, token)?, None)
            .map_err(invalid)?;
        batches(reader, spec, threshold, workers, token)
    } else {
        let reader = arrow_ipc::reader::StreamReader::try_new(reader, None).map_err(invalid)?;
        batches(reader, spec, threshold, workers, token)
    }
}

fn seekable(mut reader: impl Read, token: Option<&CancellationToken>) -> io::Result<std::fs::File> {
    let mut file = tempfile::tempfile()?;
    copy_cancellable(&mut reader, &mut file, token)?;
    file.rewind()?;
    Ok(file)
}

fn batches(
    reader: impl RecordBatchReader,
    spec: Specification,
    threshold: Option<usize>,
    workers: usize,
    token: Option<&CancellationToken>,
) -> io::Result<Index> {
    cancel::check(token)?;
    let schema = reader.schema();
    validate_schema(&schema)?;
    let mut pipeline = Pipeline::new(spec, threshold, workers, token);
    let root = open(&mut pipeline, None, 0, "", Kind::Object)?;
    let rows = open(&mut pipeline, Some(root), 0, "rows", Kind::Array)?;
    let mut tracker = arrow_ipc::writer::DictionaryTracker::new(true);
    let encoded = arrow_ipc::convert::IpcSchemaEncoder::new()
        .with_dictionary_tracker(&mut tracker)
        .schema_to_fb(&schema);
    let mut schema_node = leaf(spec, Kind::Bytes, &[encoded.finished_data()]);
    schema_node.identity = "schema".into();
    pipeline.push(root, 1, schema_node)?;
    let mut ordinal = 0;
    for batch in reader {
        cancel::check(token)?;
        let batch = batch.map_err(invalid)?;
        for column in batch.columns() {
            validate_floats(column.as_ref(), token)?;
        }
        for index in 0..batch.num_rows() {
            cancel::check(token)?;
            let cells = batch
                .columns()
                .iter()
                .map(|column| cell(spec, column.as_ref(), index, 0, token))
                .collect::<io::Result<Vec<_>>>()?;
            pipeline.push(rows, ordinal, array(spec, ordinal.to_string(), cells))?;
            ordinal += 1;
        }
    }
    pipeline.close(rows.id, rows.kind, Some(root), 0, "rows")?;
    pipeline.close(root.id, root.kind, None, 0, "")?;
    pipeline.finish()
}

fn validate_schema(schema: &Schema) -> io::Result<()> {
    let mut names = std::collections::HashSet::new();
    for field in schema.fields() {
        if !names.insert(field.name()) {
            return Err(invalid("duplicate Arrow field names are unsupported"));
        }
    }
    Ok(())
}

// Reject non-finite values even in dictionary values or nested buffers that
// happen to be unreferenced by this batch's logical rows.
fn validate_floats(array: &dyn Array, token: Option<&CancellationToken>) -> io::Result<()> {
    fn finite<T: arrow_array::types::ArrowPrimitiveType>(
        array: &arrow_array::PrimitiveArray<T>,
        is_finite: impl Fn(T::Native) -> bool,
        token: Option<&CancellationToken>,
    ) -> io::Result<()> {
        for (index, value) in array.iter().flatten().enumerate() {
            if index % 4096 == 0 {
                cancel::check(token)?;
            }
            if !is_finite(value) {
                return Err(invalid("non-finite Arrow floating-point value"));
            }
        }
        Ok(())
    }
    cancel::check(token)?;
    if let Some(values) = array.as_primitive_opt::<Float16Type>() {
        finite(
            values,
            <<Float16Type as arrow_array::types::ArrowPrimitiveType>::Native>::is_finite,
            token,
        )?;
    } else if let Some(values) = array.as_primitive_opt::<Float32Type>() {
        finite(values, f32::is_finite, token)?;
    } else if let Some(values) = array.as_primitive_opt::<Float64Type>() {
        finite(values, f64::is_finite, token)?;
    }
    for child in array.to_data().child_data() {
        validate_floats(arrow_array::make_array(child.clone()).as_ref(), token)?;
    }
    Ok(())
}

#[allow(clippy::too_many_lines)] // Exhaustive Arrow datatype dispatch.
fn cell(
    spec: Specification,
    value: &dyn Array,
    index: usize,
    depth: usize,
    token: Option<&CancellationToken>,
) -> io::Result<Node> {
    cancel::check(token)?;
    if depth > 128 {
        return Err(invalid("Arrow nesting limit exceeded"));
    }
    if value.is_null(index) {
        return Ok(null(spec, ""));
    }
    let bytes = |value: &[u8]| leaf(spec, Kind::Bytes, &[value]);
    let list = |values: &dyn Array| -> io::Result<Node> {
        let mut children = Vec::with_capacity(values.len());
        for index in 0..values.len() {
            cancel::check(token)?;
            children.push(cell(spec, values, index, depth + 1, token)?);
        }
        Ok(array(spec, "", children))
    };
    macro_rules! dictionary {
        ($ty:ty) => {{
            let dictionary = value.as_dictionary::<$ty>();
            let key = dictionary
                .key(index)
                .ok_or_else(|| invalid("invalid Arrow dictionary key"))?;
            return cell(spec, dictionary.values().as_ref(), key, depth + 1, token);
        }};
    }
    macro_rules! run {
        ($ty:ty) => {{
            let run = value.as_run::<$ty>();
            return cell(
                spec,
                run.values().as_ref(),
                run.get_physical_index(index),
                depth + 1,
                token,
            );
        }};
    }
    Ok(match value.data_type() {
        DataType::Null => null(spec, ""),
        DataType::Boolean => boolean(spec, "", value.as_boolean().value(index)),
        DataType::Utf8 => string(spec, "", value.as_string::<i32>().value(index)),
        DataType::LargeUtf8 => string(spec, "", value.as_string::<i64>().value(index)),
        DataType::Utf8View => string(spec, "", value.as_string_view().value(index)),
        DataType::Binary => bytes(value.as_binary::<i32>().value(index)),
        DataType::LargeBinary => bytes(value.as_binary::<i64>().value(index)),
        DataType::BinaryView => bytes(value.as_binary_view().value(index)),
        DataType::FixedSizeBinary(_) => bytes(value.as_fixed_size_binary().value(index)),
        DataType::List(_) => list(value.as_list::<i32>().value(index).as_ref())?,
        DataType::LargeList(_) => list(value.as_list::<i64>().value(index).as_ref())?,
        DataType::ListView(_) => list(value.as_list_view::<i32>().value(index).as_ref())?,
        DataType::LargeListView(_) => list(value.as_list_view::<i64>().value(index).as_ref())?,
        DataType::FixedSizeList(_, _) => list(value.as_fixed_size_list().value(index).as_ref())?,
        DataType::Map(_, _) => {
            let map = value
                .as_any()
                .downcast_ref::<MapArray>()
                .ok_or_else(|| invalid("invalid Arrow map"))?;
            list(&map.value(index))?
        }
        DataType::Struct(_) => {
            let fields = value
                .as_struct()
                .columns()
                .iter()
                .map(|child| cell(spec, child.as_ref(), index, depth + 1, token))
                .collect::<io::Result<Vec<_>>>()?;
            array(spec, "", fields)
        }
        DataType::Union(_, _) => {
            let union = value.as_union();
            let type_id = union.type_id(index);
            array(
                spec,
                "",
                vec![
                    bytes(&type_id.to_le_bytes()),
                    cell(
                        spec,
                        union.child(type_id).as_ref(),
                        union.value_offset(index),
                        depth + 1,
                        token,
                    )?,
                ],
            )
        }
        DataType::Dictionary(key, _) => match key.as_ref() {
            DataType::Int8 => dictionary!(Int8Type),
            DataType::Int16 => dictionary!(Int16Type),
            DataType::Int32 => dictionary!(Int32Type),
            DataType::Int64 => dictionary!(Int64Type),
            DataType::UInt8 => dictionary!(UInt8Type),
            DataType::UInt16 => dictionary!(UInt16Type),
            DataType::UInt32 => dictionary!(UInt32Type),
            DataType::UInt64 => dictionary!(UInt64Type),
            _ => return Err(invalid("unsupported Arrow dictionary key type")),
        },
        DataType::RunEndEncoded(run_ends, _) => match run_ends.data_type() {
            DataType::Int16 => run!(Int16Type),
            DataType::Int32 => run!(Int32Type),
            DataType::Int64 => run!(Int64Type),
            _ => return Err(invalid("unsupported Arrow run-end type")),
        },
        DataType::Float16 => {
            let value = value.as_primitive::<Float16Type>().value(index);
            if !value.is_finite() {
                return Err(invalid("non-finite Arrow floating-point value"));
            }
            bytes(&value.to_bits().to_le_bytes())
        }
        DataType::Float32 => {
            let value = value.as_primitive::<Float32Type>().value(index);
            if !value.is_finite() {
                return Err(invalid("non-finite Arrow floating-point value"));
            }
            bytes(&value.to_bits().to_le_bytes())
        }
        DataType::Float64 => {
            let value = value.as_primitive::<Float64Type>().value(index);
            if !value.is_finite() {
                return Err(invalid("non-finite Arrow floating-point value"));
            }
            bytes(&value.to_bits().to_le_bytes())
        }
        DataType::Interval(IntervalUnit::DayTime) => {
            let value = value.as_primitive::<IntervalDayTimeType>().value(index);
            let mut encoded = [0; 8];
            encoded[..4].copy_from_slice(&value.days.to_le_bytes());
            encoded[4..].copy_from_slice(&value.milliseconds.to_le_bytes());
            bytes(&encoded)
        }
        DataType::Interval(IntervalUnit::MonthDayNano) => {
            let value = value
                .as_primitive::<IntervalMonthDayNanoType>()
                .value(index);
            let mut encoded = [0; 16];
            encoded[..4].copy_from_slice(&value.months.to_le_bytes());
            encoded[4..8].copy_from_slice(&value.days.to_le_bytes());
            encoded[8..].copy_from_slice(&value.nanoseconds.to_le_bytes());
            bytes(&encoded)
        }
        data_type => {
            let width = data_type
                .primitive_width()
                .ok_or_else(|| invalid("unsupported Arrow datatype"))?;
            let data = value.to_data();
            let start = (data.offset() + index) * width;
            let value = &data.buffers()[0][start..start + width];
            #[cfg(target_endian = "little")]
            {
                bytes(value)
            }
            #[cfg(target_endian = "big")]
            {
                let mut value = value.to_vec();
                value.reverse();
                bytes(&value)
            }
        }
    })
}
