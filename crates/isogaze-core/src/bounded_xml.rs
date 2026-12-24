use std::io::{self, BufRead, Read};

use quick_xml::{Reader, encoding::Decoder, events::Event};

const RECORD_BYTES: usize = 256 * 1024;

pub(crate) struct BoundedXml<R> {
    reader: Reader<RecordLimit<R>>,
}

impl<R: BufRead> BoundedXml<R> {
    pub(crate) fn new(reader: R) -> Self {
        Self {
            reader: Reader::from_reader(RecordLimit {
                reader,
                remaining: RECORD_BYTES,
            }),
        }
    }

    pub(crate) fn decoder(&self) -> Decoder {
        self.reader.decoder()
    }

    pub(crate) fn input_mut(&mut self) -> &mut R {
        &mut self.reader.get_mut().reader
    }

    pub(crate) fn read_event_into<'a>(
        &mut self,
        buffer: &'a mut Vec<u8>,
    ) -> Result<Event<'a>, quick_xml::Error> {
        self.reader.get_mut().remaining = RECORD_BYTES;
        self.reader.read_event_into(buffer)
    }
}

struct RecordLimit<R> {
    reader: R,
    remaining: usize,
}

impl<R: BufRead> Read for RecordLimit<R> {
    fn read(&mut self, destination: &mut [u8]) -> io::Result<usize> {
        if destination.is_empty() {
            return Ok(0);
        }
        let available = self.fill_buf()?;
        let count = available.len().min(destination.len());
        destination[..count].copy_from_slice(&available[..count]);
        self.consume(count);
        Ok(count)
    }
}

impl<R: BufRead> BufRead for RecordLimit<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        let available = self.reader.fill_buf()?;
        if self.remaining == 0 && !available.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "collection XML record exceeds 256 KiB",
            ));
        }
        Ok(&available[..available.len().min(self.remaining)])
    }

    fn consume(&mut self, count: usize) {
        self.remaining -= count;
        self.reader.consume(count);
    }
}
