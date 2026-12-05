//! The Tabular (block 3) and Graphic (block 2) Alphanumeric Blocks: the
//! text pages a product carries beside its picture (ICD 2620001, Figure
//! 3-6 sheets 9 and 10). The storm-cell products keep their tables here.

use super::{
    graphic::{self, GraphicPacket},
    symbology::Reader,
    ParseError, PAYLOAD_OFFSET,
};

const GRAPHIC_BLOCK_ID: u16 = 2;
const TABULAR_BLOCK_ID: u16 = 3;
const END_OF_PAGE: i16 = -1;

/// The Tabular Alphanumeric Block: pages of up to 17 lines of 80 characters.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TabularBlock {
    /// Each page's lines, trailing blanks trimmed.
    pub pages: Vec<Vec<String>>,
}

impl TabularBlock {
    /// Every line of every page, in order.
    pub fn lines(&self) -> impl Iterator<Item = &str> {
        self.pages.iter().flatten().map(String::as_str)
    }
}

/// The Graphic Alphanumeric Block: pages of text and grid-line packets in
/// screen coordinates (see [`graphic`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GraphicBlock {
    pub pages: Vec<Vec<GraphicPacket>>,
}

/// Decodes the Tabular Alphanumeric Block at `offset_halfwords` (PDB HW
/// 59–60) of the logical message.
///
/// Layout: divider, block ID 3, block length (4 bytes), a second Message
/// Header and PDB, divider, the page count; then each page's lines as
/// (character count, characters), ended by −1.
pub fn decode_tabular(message: &[u8], offset_halfwords: u32) -> Result<TabularBlock, ParseError> {
    let mut r = Reader::at(message, offset_halfwords as usize * 2)?;
    block_header(&mut r, TABULAR_BLOCK_ID)?;
    r.bytes(PAYLOAD_OFFSET)?;
    r.divider()?;
    let page_count = r.u16()?;
    let mut pages = Vec::with_capacity(usize::from(page_count.min(48)));
    for _ in 0..page_count {
        let mut lines = Vec::new();
        loop {
            let count = r.i16()?;
            if count == END_OF_PAGE {
                break;
            }
            let count = usize::try_from(count).map_err(|_| ParseError::Truncated {
                offset: r.offset(),
                needed: 0,
                available: 0,
            })?;
            lines.push(graphic::text(r.bytes(count)?));
        }
        pages.push(lines);
    }
    Ok(TabularBlock { pages })
}

/// Decodes the Graphic Alphanumeric Block at `offset_halfwords` (PDB HW
/// 57–58).
///
/// Layout: divider, block ID 2, block length (4 bytes), the page count;
/// then each page's number, its length in bytes, and its packets.
pub fn decode_graphic(message: &[u8], offset_halfwords: u32) -> Result<GraphicBlock, ParseError> {
    let mut r = Reader::at(message, offset_halfwords as usize * 2)?;
    block_header(&mut r, GRAPHIC_BLOCK_ID)?;
    let page_count = r.u16()?;
    let mut pages = Vec::with_capacity(usize::from(page_count.min(48)));
    for _ in 0..page_count {
        let _number = r.u16()?;
        let length = usize::from(r.u16()?);
        let mut page = r.sub(length)?;
        let (packets, _skipped) = graphic::decode_packets(&mut page)?;
        pages.push(packets);
    }
    Ok(GraphicBlock { pages })
}

/// Reads the divider, checks the block ID, and skips the block length.
fn block_header(r: &mut Reader<'_>, expected: u16) -> Result<(), ParseError> {
    r.divider()?;
    let found = r.u16()?;
    if found != expected {
        return Err(ParseError::BadAlphanumericBlock { expected, found });
    }
    r.u32()?;
    Ok(())
}
