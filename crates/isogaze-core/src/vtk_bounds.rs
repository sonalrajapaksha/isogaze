//! Bounded ASCII VTU point bounds, with metadata validation on a separate pass.
use crate::{
    VtkDtype,
    catalog::{VtuCatalog, catalog_vtu_ascii, skip_data_array_payload},
    vtk_xml::VtkXmlError,
};
use quick_xml::{Reader, events::Event};
use std::{
    fs::File,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum BoundsError {
    #[error(transparent)]
    Catalog(#[from] VtkXmlError),
    #[error("I/O at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid or unsupported ASCII point payload: {0}")]
    Payload(&'static str),
    #[error("source changed during bounds discovery")]
    Changed,
}

/// Per-axis `[min, max]` of the finite points.
pub type PointBounds = [[f64; 2]; 3];

/// Scan metadata and exact finite point bounds without allocating the point array.
/// Plain ASCII Float32/Float64 point arrays are supported; markup inside point data is rejected.
pub fn catalog_vtu_ascii_with_bounds(
    path: impl AsRef<Path>,
) -> Result<(VtuCatalog, Option<PointBounds>), BoundsError> {
    let path = path.as_ref();
    let metadata = std::fs::metadata(path).map_err(|source| BoundsError::Io {
        path: path.into(),
        source,
    })?;
    let catalog = catalog_vtu_ascii(path)?;
    let file = File::open(path).map_err(|source| BoundsError::Io {
        path: path.into(),
        source,
    })?;
    let mut xml = Reader::from_reader(BufReader::new(file));
    let mut event = Vec::new();
    let mut in_points = false;
    let mut found = false;
    let mut bounds = None;
    loop {
        event.clear();
        match xml.read_event_into(&mut event).map_err(VtkXmlError::from)? {
            Event::Start(tag) if tag.name().as_ref() == b"Points" => in_points = true,
            Event::End(tag) if tag.name().as_ref() == b"Points" => in_points = false,
            Event::Start(tag) if tag.name().as_ref() == b"DataArray" && in_points => {
                if found {
                    return Err(BoundsError::Payload("multiple point arrays"));
                }
                found = true;
                let dtype = catalog
                    .points
                    .as_ref()
                    .ok_or(BoundsError::Payload("missing point declaration"))?
                    .dtype;
                if !matches!(dtype, VtkDtype::Float32 | VtkDtype::Float64) {
                    return Err(BoundsError::Payload(
                        "point type must be Float32 or Float64",
                    ));
                }
                bounds = scan_points(xml.get_mut(), catalog.number_of_points, dtype)?;
                event.clear();
                match xml.read_event_into(&mut event).map_err(VtkXmlError::from)? {
                    Event::End(tag) if tag.name().as_ref() == b"DataArray" => {}
                    _ => return Err(BoundsError::Payload("markup in point array")),
                }
            }
            Event::Start(tag) if tag.name().as_ref() == b"DataArray" => {
                skip_data_array_payload(&mut xml, false)?
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if catalog.number_of_points != 0 && !found {
        return Err(BoundsError::Payload("missing points"));
    }
    let after = std::fs::metadata(path).map_err(|source| BoundsError::Io {
        path: path.into(),
        source,
    })?;
    if metadata.len() != after.len() || metadata.modified().ok() != after.modified().ok() {
        return Err(BoundsError::Changed);
    }
    Ok((catalog, bounds))
}
fn scan_points<R: BufRead>(
    reader: &mut R,
    points: usize,
    dtype: VtkDtype,
) -> Result<Option<[[f64; 2]; 3]>, BoundsError> {
    let expected = points
        .checked_mul(3)
        .ok_or(BoundsError::Payload("point count overflow"))?;
    let mut token = Vec::with_capacity(32);
    let mut count = 0usize;
    let mut bounds: Option<[[f64; 2]; 3]> = None;
    let mut accept = |token: &mut Vec<u8>| -> Result<(), BoundsError> {
        if token.is_empty() {
            return Ok(());
        }
        let text = std::str::from_utf8(token)
            .map_err(|_| BoundsError::Payload("invalid point encoding"))?;
        let value = match dtype {
            VtkDtype::Float32 => text.parse::<f32>().map(f64::from),
            _ => text.parse::<f64>(),
        }
        .map_err(|_| BoundsError::Payload("invalid point value"))?;
        if !value.is_finite() || count >= expected {
            return Err(BoundsError::Payload("nonfinite or excess point values"));
        }
        let b = bounds.get_or_insert([[f64::INFINITY, f64::NEG_INFINITY]; 3]);
        let axis = count % 3;
        b[axis][0] = b[axis][0].min(value);
        b[axis][1] = b[axis][1].max(value);
        count += 1;
        token.clear();
        Ok(())
    };
    loop {
        let data = reader
            .fill_buf()
            .map_err(|_| BoundsError::Payload("point read failed"))?;
        if data.is_empty() {
            return Err(BoundsError::Payload("truncated point array"));
        }
        let mut used = 0;
        let mut end = false;
        for &byte in data {
            if byte == b'<' {
                end = true;
                break;
            }
            used += 1;
            if byte.is_ascii_whitespace() {
                accept(&mut token)?;
            } else {
                if token.len() >= 128 {
                    return Err(BoundsError::Payload("point token too long"));
                }
                token.push(byte);
            }
        }
        reader.consume(used);
        if end {
            accept(&mut token)?;
            break;
        }
    }
    if count != expected {
        return Err(BoundsError::Payload("point value count mismatch"));
    }
    Ok(bounds)
}
