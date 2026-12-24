//! The frame as a grid of styled cells, and its SHA-256 digest.
//!
//! A cell holds one cluster and a semantic style, never an escape sequence. A two-column
//! character takes its cell and a continuation cell after it. Writes clip at the right edge
//! and the bottom: a two-column character that would cross the right edge is replaced by a
//! space, so a frame never holds half a character, and no size, including zero, panics.

use sha2::{Digest, Sha256};

use super::unicode;

/// What a cell means. Themes map these names to colors; colorless and plain output ignore them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Style {
    Plain,
    Muted,
    Title,
    Heading,
    Focus,
    Selected,
    Queued,
    Running,
    Blocked,
    Recovering,
    Passed,
    Failed,
    Paused,
    Cancelled,
    Unreported,
    Skipped,
    Warning,
    Edge,
    LineNumber,
    ActiveLine,
    Highlight,
    Cursor,
    Log,
}

impl Style {
    pub const ALL: [Style; 23] = [
        Style::Plain,
        Style::Muted,
        Style::Title,
        Style::Heading,
        Style::Focus,
        Style::Selected,
        Style::Queued,
        Style::Running,
        Style::Blocked,
        Style::Recovering,
        Style::Passed,
        Style::Failed,
        Style::Paused,
        Style::Cancelled,
        Style::Unreported,
        Style::Skipped,
        Style::Warning,
        Style::Edge,
        Style::LineNumber,
        Style::ActiveLine,
        Style::Highlight,
        Style::Cursor,
        Style::Log,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Style::Plain => "plain",
            Style::Muted => "muted",
            Style::Title => "title",
            Style::Heading => "heading",
            Style::Focus => "focus",
            Style::Selected => "selected",
            Style::Queued => "queued",
            Style::Running => "running",
            Style::Blocked => "blocked",
            Style::Recovering => "recovering",
            Style::Passed => "passed",
            Style::Failed => "failed",
            Style::Paused => "paused",
            Style::Cancelled => "cancelled",
            Style::Unreported => "unreported",
            Style::Skipped => "skipped",
            Style::Warning => "warning",
            Style::Edge => "edge",
            Style::LineNumber => "line-number",
            Style::ActiveLine => "active-line",
            Style::Highlight => "highlight",
            Style::Cursor => "cursor",
            Style::Log => "log",
        }
    }

    pub fn from_name(name: &str) -> Option<Style> {
        Style::ALL.into_iter().find(|style| style.name() == name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    /// One cluster, or empty in the continuation cell of a two-column character.
    pub text: String,
    pub width: u8,
    pub continuation: bool,
    pub style: Style,
}

impl Cell {
    fn blank(style: Style) -> Cell {
        Cell {
            text: " ".to_owned(),
            width: 1,
            continuation: false,
            style,
        }
    }

    fn continuation(style: Style) -> Cell {
        Cell {
            text: String::new(),
            width: 0,
            continuation: true,
            style,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameBuffer {
    cols: u16,
    rows: u16,
    cells: Vec<Cell>,
}

impl FrameBuffer {
    pub fn new(cols: u16, rows: u16) -> FrameBuffer {
        FrameBuffer {
            cols,
            rows,
            cells: vec![Cell::blank(Style::Plain); usize::from(cols) * usize::from(rows)],
        }
    }

    pub fn cols(&self) -> u16 {
        self.cols
    }

    pub fn rows(&self) -> u16 {
        self.rows
    }

    pub fn cell(&self, x: u16, y: u16) -> Option<&Cell> {
        self.index(x, y).and_then(|i| self.cells.get(i))
    }

    fn index(&self, x: u16, y: u16) -> Option<usize> {
        (x < self.cols && y < self.rows)
            .then(|| usize::from(y) * usize::from(self.cols) + usize::from(x))
    }

    fn set(&mut self, x: u16, y: u16, cell: Cell) {
        if let Some(i) = self.index(x, y) {
            self.cells[i] = cell;
        }
    }

    /// Blank both halves of a two-column character that a write is about to break.
    fn release(&mut self, x: u16, y: u16) {
        let Some(cell) = self.cell(x, y).cloned() else {
            return;
        };
        if cell.continuation && x > 0 {
            let style = self.cell(x - 1, y).map_or(Style::Plain, |c| c.style);
            self.set(x - 1, y, Cell::blank(style));
        }
        if cell.width == 2 {
            let style = self.cell(x + 1, y).map_or(Style::Plain, |c| c.style);
            self.set(x + 1, y, Cell::blank(style));
        }
    }

    /// Write `text` from column `x` of row `y`, up to the right edge. Returns the next column.
    pub fn put(&mut self, x: u16, y: u16, text: &str, style: Style) -> u16 {
        self.put_clipped(x, y, self.cols, text, style)
    }

    /// Write `text` from column `x` up to, not including, column `limit`. Returns the next column.
    pub fn put_clipped(&mut self, x: u16, y: u16, limit: u16, text: &str, style: Style) -> u16 {
        let limit = limit.min(self.cols);
        if y >= self.rows {
            return x;
        }
        let mut x = x;
        for cluster in unicode::clusters(text) {
            if cluster.width == 0 {
                self.attach(x, y, limit, &cluster.text, style);
                continue;
            }
            let width = u16::from(cluster.width);
            if x >= limit {
                break;
            }
            if x + width > limit {
                // A wide character that would cross the edge: a space, never half of it.
                self.release(x, y);
                self.set(x, y, Cell::blank(style));
                x += 1;
                break;
            }
            self.release(x, y);
            if width == 2 {
                self.release(x + 1, y);
            }
            self.set(
                x,
                y,
                Cell {
                    text: cluster.text,
                    width: cluster.width,
                    continuation: false,
                    style,
                },
            );
            if width == 2 {
                self.set(x + 1, y, Cell::continuation(style));
            }
            x += width;
        }

        x
    }

    /// A mark with no base in its own text joins the cell before `x`, or a space at column 0.
    fn attach(&mut self, x: u16, y: u16, limit: u16, mark: &str, style: Style) {
        if x > limit {
            return;
        }
        if x == 0 {
            if limit > 0 {
                self.release(0, y);
                let mut base = Cell::blank(style);
                base.text.push_str(mark);
                self.set(0, y, base);
            }
            return;
        }
        let mut lead = x - 1;
        if self.cell(lead, y).is_some_and(|c| c.continuation) && lead > 0 {
            lead -= 1;
        }
        if let Some(i) = self.index(lead, y) {
            self.cells[i].text.push_str(mark);
        }
    }

    /// The cells of row `y` that are drawn, skipping continuation cells.
    pub fn row(&self, y: u16) -> impl Iterator<Item = &Cell> {
        let start = usize::from(y) * usize::from(self.cols);
        let end = if y < self.rows {
            start + usize::from(self.cols)
        } else {
            start
        };
        self.cells
            .get(start..end)
            .unwrap_or_default()
            .iter()
            .filter(|cell| !cell.continuation)
    }

    /// Each row as text, with trailing spaces removed.
    pub fn lines(&self) -> Vec<String> {
        (0..self.rows)
            .map(|y| {
                let line: String = self.row(y).map(|cell| cell.text.as_str()).collect();
                line.trim_end_matches(' ').to_owned()
            })
            .collect()
    }

    /// Runs of equal style along row `y`, after trailing spaces are removed as in [`Self::lines`].
    pub fn runs(&self, y: u16) -> Vec<(Style, String)> {
        let cells: Vec<&Cell> = self.row(y).collect();
        let keep = cells
            .iter()
            .rposition(|cell| cell.text != " ")
            .map_or(0, |last| last + 1);
        let mut runs: Vec<(Style, String)> = Vec::new();
        for cell in &cells[..keep] {
            match runs.last_mut() {
                Some((style, text)) if *style == cell.style => text.push_str(&cell.text),
                _ => runs.push((cell.style, cell.text.clone())),
            }
        }

        runs
    }

    /// SHA-256 over a canonical form of the cells and the metadata that gives them meaning.
    pub fn digest(&self, metadata: &[(&str, &str)]) -> String {
        let mut hash = Sha256::new();
        hash.update(b"molly-term-frame/1\n");
        for (key, value) in metadata {
            hash.update(key.as_bytes());
            hash.update(b"=");
            hash.update(value.as_bytes());
            hash.update(b"\n");
        }
        hash.update(format!("size={}x{}\n", self.cols, self.rows).as_bytes());
        for y in 0..self.rows {
            let start = usize::from(y) * usize::from(self.cols);
            for cell in &self.cells[start..start + usize::from(self.cols)] {
                hash.update(cell.text.as_bytes());
                hash.update([0x1f]);
                hash.update(cell.style.name().as_bytes());
                hash.update([0x1f]);
                hash.update([if cell.continuation {
                    b'c'
                } else {
                    b'0' + cell.width
                }]);
                hash.update([0x1e]);
            }
            hash.update(b"\n");
        }

        format!("sha256:{:x}", hash.finalize())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn term_render_zero_and_tiny_buffers_never_panic() {
        for (cols, rows) in [(0, 0), (0, 3), (3, 0), (1, 1), (2, 1)] {
            let mut buffer = FrameBuffer::new(cols, rows);
            buffer.put(0, 0, "設定✅ab", Style::Plain);
            buffer.put(5, 5, "x", Style::Plain);
            buffer.put(0, 0, "\u{301}", Style::Plain);
            buffer.put(0, 9, "off the bottom", Style::Focus);
            assert_eq!(buffer.lines().len(), usize::from(rows));
            assert!(buffer.digest(&[]).starts_with("sha256:"));
        }
    }

    #[test]
    fn term_render_wide_character_at_the_edge_becomes_a_space() {
        let mut buffer = FrameBuffer::new(5, 1);
        let next = buffer.put(0, 0, "ab設定", Style::Plain);
        assert_eq!(buffer.lines(), vec!["ab設"]);
        assert_eq!(next, 5, "the edge column holds a space");

        let mut buffer = FrameBuffer::new(4, 1);
        buffer.put(0, 0, "abc設", Style::Title);
        let edge = buffer.cell(3, 0).cloned();
        assert_eq!(edge.as_ref().map(|c| c.text.as_str()), Some(" "));
        assert_eq!(edge.map(|c| c.style), Some(Style::Title));
        assert!((0..4).all(|x| buffer.cell(x, 0).is_some_and(|c| !c.continuation)));
    }

    #[test]
    fn term_render_overwriting_half_of_a_wide_character_blanks_the_other_half() {
        let mut buffer = FrameBuffer::new(6, 1);
        buffer.put(0, 0, "設定", Style::Plain);
        buffer.put(1, 0, "x", Style::Plain);
        assert_eq!(buffer.lines(), vec![" x定"]);
        buffer.put(2, 0, "y", Style::Plain);
        assert_eq!(buffer.lines(), vec![" xy"]);
    }

    #[test]
    fn term_render_marks_attach_to_the_preceding_cell() {
        let mut buffer = FrameBuffer::new(6, 1);
        let next = buffer.put(0, 0, "e", Style::Plain);
        buffer.put(next, 0, "\u{301}x", Style::Plain);
        assert_eq!(buffer.cell(0, 0).map(|c| c.text.as_str()), Some("e\u{301}"));
        assert_eq!(buffer.lines(), vec!["e\u{301}x"]);

        let mut buffer = FrameBuffer::new(6, 1);
        buffer.put(0, 0, "設", Style::Plain);
        buffer.put(2, 0, "\u{3099}", Style::Plain);
        assert_eq!(
            buffer.cell(0, 0).map(|c| c.text.as_str()),
            Some("設\u{3099}")
        );
    }

    #[test]
    fn term_render_clipped_writes_stop_at_the_limit() {
        let mut buffer = FrameBuffer::new(10, 1);
        let next = buffer.put_clipped(2, 0, 5, "abcdef", Style::Plain);
        assert_eq!(next, 5);
        assert_eq!(buffer.lines(), vec!["  abc"]);
    }

    #[test]
    fn term_render_digest_follows_cells_and_metadata() {
        let mut a = FrameBuffer::new(4, 2);
        a.put(0, 0, "ab", Style::Plain);
        let b = a.clone();
        assert_eq!(a.digest(&[("scene", "x")]), b.digest(&[("scene", "x")]));
        assert_ne!(a.digest(&[("scene", "x")]), a.digest(&[("scene", "y")]));
        let mut c = a.clone();
        c.put(0, 0, "ab", Style::Focus);
        assert_ne!(a.digest(&[]), c.digest(&[]), "style is part of the digest");
    }

    #[test]
    fn term_render_runs_group_styles_and_drop_trailing_blanks() {
        let mut buffer = FrameBuffer::new(10, 1);
        let next = buffer.put(0, 0, "ab", Style::Title);
        buffer.put(next, 0, "設", Style::Running);
        assert_eq!(
            buffer.runs(0),
            vec![
                (Style::Title, "ab".to_owned()),
                (Style::Running, "設".to_owned())
            ]
        );
    }
}
