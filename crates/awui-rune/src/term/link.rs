//! What a Ctrl+click on the terminal opens: the cell's OSC 8 link, else a web address written in the text, read across
//! the rows it wraps over. Only http and https, and never an address that names a user before its host: a program's output
//! chooses these, and `https://github.com@elsewhere/` is made to be misread.

use libghostty_vt::{Error, point::{Coordinate, Point}};

use super::screen::{Grid, Screen};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub url: String,
    /// The cells it covers, a run per row: row, first column, the column past its last.
    pub runs: Vec<(u16, u16, u16)>,
}

impl Screen {
    pub fn link_at(&self, grid: &Grid, row: u16, col: u16) -> Option<Link> {
        let linked = |c: u16| grid.cell(row, c).is_some_and(|cell| cell.linked);
        if !linked(col) {
            return written_link(grid, row, col);
        }
        let url = self.osc8(row, col)?;
        let same = |c: u16| linked(c) && self.osc8(row, c).as_deref() == Some(&url);
        let (mut from, mut to) = (col, col + 1);
        while from > 0 && same(from - 1) {
            from -= 1;
        }
        while same(to) {
            to += 1;
        }
        // The specification allows only printable ASCII in the address; anything else could be drawn as another one.
        (url.bytes().all(|b| b.is_ascii_graphic()) && safe(&url)).then_some(Link { url, runs: vec![(row, from, to)] })
    }

    fn osc8(&self, row: u16, col: u16) -> Option<String> {
        let at = self.terminal().grid_ref(Point::Viewport(Coordinate { x: col, y: u32::from(row) })).ok()?;
        let mut buf = vec![0; 256];
        let len = match at.hyperlink_uri(&mut buf) {
            Err(Error::OutOfSpace { required }) => {
                buf.resize(required, 0);
                at.hyperlink_uri(&mut buf).ok()?
            }
            read => read.ok()?,
        };
        buf.truncate(len);
        String::from_utf8(buf).ok().filter(|url| !url.is_empty())
    }
}

fn safe(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")) && !host.is_empty() && !host.contains(['@', '\\'])
}

fn written_link(grid: &Grid, row: u16, col: u16) -> Option<Link> {
    let wraps = |r: u16| grid.lines.get(usize::from(r)).is_some_and(|line| line.wraps);
    let stops = |c: char| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '`' | '<' | '>' | '|');
    let (mut first, mut last) = (row, row);
    while first > 0 && wraps(first - 1) {
        first -= 1;
    }
    while last + 1 < grid.rows && wraps(last) {
        last += 1;
    }
    // The word under the pointer, each character with the cell it sits in.
    let mut word: Vec<(char, u16, u16)> = Vec::new();
    let mut inside = false;
    'line: for r in first..=last {
        for (c, cell) in (0u16..).zip(&grid.lines.get(usize::from(r))?.cells) {
            let here = (r, c) == (row, col);
            if cell.spacer {
                inside |= here;
                continue;
            }
            if cell.ch.chars().next().is_none_or(stops) {
                if inside {
                    break 'line;
                }
                if here {
                    return None;
                }
                word.clear();
                continue;
            }
            inside |= here;
            word.extend(cell.ch.chars().map(|ch| (ch, r, c)));
        }
    }
    let begins = |at: usize, scheme: &str| word.len() >= at + scheme.len() && scheme.chars().zip(&word[at..]).all(|(a, (b, ..))| a == b.to_ascii_lowercase());
    let start = (0..word.len()).find(|&at| begins(at, "https://") || begins(at, "http://"))?;
    let mut word = &word[start..];
    // A sentence's full stop is not part of the address, nor is a bracket that opened before it.
    while let Some(&(end, ..)) = word.last() {
        let count = |wanted: char| word.iter().filter(|(ch, ..)| *ch == wanted).count();
        let extra = match end {
            '.' | ',' | ';' | ':' | '!' | '?' => true,
            ')' => count(')') > count('('),
            ']' => count(']') > count('['),
            '}' => count('}') > count('{'),
            _ => false,
        };
        if !extra {
            break;
        }
        word = &word[..word.len() - 1];
    }
    let mut runs: Vec<(u16, u16, u16)> = Vec::new();
    for &(_, r, c) in word {
        let past = c + if grid.cell(r, c).is_some_and(|cell| cell.wide) { 2 } else { 1 };
        match runs.last_mut() {
            Some(run) if run.0 == r => run.2 = past,
            _ => runs.push((r, c, past)),
        }
    }
    let url: String = word.iter().map(|(ch, ..)| ch).collect();
    (safe(&url) && runs.iter().any(|&(r, from, to)| r == row && (from..to).contains(&col))).then_some(Link { url, runs })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(cols: u16, text: &str) -> (Screen, Grid) {
        let mut screen = Screen::new(cols, 6).unwrap();
        screen.feed(text);
        let grid = screen.snapshot();
        (screen, grid)
    }

    #[test]
    fn an_osc8_link_opens_its_address_only_from_its_own_cells() {
        let (s, grid) = screen(40, "\x1b]8;;https://a.example/x\x1b\\one\x1b]8;;\x1b\\\x1b]8;;https://b.example/\x1b\\two\x1b]8;;\x1b\\ no");
        assert_eq!(s.link_at(&grid, 0, 1), Some(Link { url: "https://a.example/x".into(), runs: vec![(0, 0, 3)] }));
        assert_eq!(s.link_at(&grid, 0, 5), Some(Link { url: "https://b.example/".into(), runs: vec![(0, 3, 6)] }));
        assert_eq!(s.link_at(&grid, 0, 7), None);
        let long = format!("https://a.example/{}", "x".repeat(600));
        let (s, grid) = screen(40, &format!("\x1b]8;;{long}\x1b\\long\x1b]8;;\x1b\\"));
        assert_eq!(s.link_at(&grid, 0, 0).unwrap().url, long);
    }

    #[test]
    fn a_link_that_could_mislead_or_run_something_is_not_one() {
        for url in ["file:///etc/passwd", "javascript:alert(1)", "https://github.com@evil.example/", "https://evil.example\\.github.com/", "https:///x"] {
            let (s, grid) = screen(60, &format!("\x1b]8;;{url}\x1b\\here\x1b]8;;\x1b\\"));
            assert_eq!(s.link_at(&grid, 0, 0), None, "{url}");
        }
        let (s, grid) = screen(60, "see https://user:pw@host.example/ now");
        assert_eq!(s.link_at(&grid, 0, 10), None);
    }

    #[test]
    fn a_written_address_is_read_across_a_wrap_without_its_punctuation() {
        let (s, grid) = screen(20, "(see https://a.example/w_(x)/page), done");
        let link = s.link_at(&grid, 1, 2).unwrap();
        assert_eq!(link.url, "https://a.example/w_(x)/page");
        assert_eq!(link.runs, vec![(0, 5, 20), (1, 0, 13)]);
        assert_eq!(s.link_at(&grid, 0, 8), Some(link));
        assert_eq!(s.link_at(&grid, 0, 2), None, "the word before it");
        assert_eq!(s.link_at(&grid, 1, 13), None, "the bracket after it");
        assert_eq!(s.link_at(&grid, 4, 2), None, "an empty row");
    }
}
