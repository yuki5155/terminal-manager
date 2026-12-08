//! ターミナル画面の文字選択 (マウスで選んでコピーする範囲)。
//!
//! 位置は画面に表示されているセルの (行, 列)。選択は行をまたいで、
//! 始点から終点までを文章の流れの順に含む (一般的なターミナルと同じ)。

pub type Cell = (u16, u16);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    /// ドラッグを始めた位置
    pub anchor: Cell,
    /// 今のマウスの位置
    pub head: Cell,
}

impl Selection {
    pub fn new(anchor: Cell, head: Cell) -> Self {
        Self { anchor, head }
    }

    /// (始点, 終点) を画面の上から下の順に並べて返す。終点のセルも選択に含む。
    pub fn ordered(&self) -> (Cell, Cell) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    pub fn contains(&self, row: u16, col: u16) -> bool {
        let (start, end) = self.ordered();
        (row, col) >= start && (row, col) <= end
    }

    /// 選んだ範囲の文字。各行の末尾の空白は取り除く。
    pub fn text(&self, screen: &vt100::Screen) -> String {
        let (start, end) = self.ordered();
        let raw = screen.contents_between(start.0, start.1, end.0, end.1 + 1);
        raw.split('\n')
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// 単語の区切りとみなす文字 (ダブルクリックで選ぶ範囲を決める)。
fn is_delimiter(s: &str) -> bool {
    s.is_empty()
        || s.chars()
            .all(|c| c.is_whitespace() || "()[]{}<>'\"`,;|".contains(c))
}

/// `(row, col)` を含む単語の範囲。区切り文字の上なら、そのセルだけを返す。
pub fn word_at(screen: &vt100::Screen, row: u16, col: u16) -> Selection {
    let (_, cols) = screen.size();
    let cols = cols.get();
    let text_at = |c: u16| -> String {
        screen
            .cell(row, c)
            .map(|cell| cell.contents().to_string())
            .unwrap_or_default()
    };
    // 全角文字の右半分にいたら、左半分 (文字の本体) から調べる
    let mut col = col.min(cols.saturating_sub(1));
    if col > 0
        && screen
            .cell(row, col)
            .is_some_and(|c| c.is_wide_continuation())
    {
        col -= 1;
    }
    if is_delimiter(&text_at(col)) {
        return Selection::new((row, col), (row, col));
    }
    let mut start = col;
    while start > 0 {
        let prev = start - 1;
        let is_cont = screen
            .cell(row, prev)
            .is_some_and(|c| c.is_wide_continuation());
        if !is_cont && is_delimiter(&text_at(prev)) {
            break;
        }
        start = prev;
    }
    let mut end = col;
    while end + 1 < cols {
        let next = end + 1;
        let is_cont = screen
            .cell(row, next)
            .is_some_and(|c| c.is_wide_continuation());
        if !is_cont && is_delimiter(&text_at(next)) {
            break;
        }
        end = next;
    }
    Selection::new((row, start), (row, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(text: &str) -> vt100::Parser {
        let mut p = vt100::Parser::new(
            std::num::NonZeroU16::new(5).unwrap(),
            std::num::NonZeroU16::new(20).unwrap(),
            0,
        );
        p.process(text.replace('\n', "\r\n").as_bytes());
        p
    }

    #[test]
    fn ordered_and_contains() {
        let s = Selection::new((2, 5), (1, 3));
        assert_eq!(s.ordered(), ((1, 3), (2, 5)));
        assert!(s.contains(1, 3));
        assert!(s.contains(1, 19));
        assert!(s.contains(2, 0));
        assert!(s.contains(2, 5));
        assert!(!s.contains(2, 6));
        assert!(!s.contains(1, 2));
    }

    #[test]
    fn text_within_line_and_across_lines() {
        let p = screen("hello world\nsecond line");
        let s = Selection::new((0, 6), (0, 10));
        assert_eq!(s.text(p.screen()), "world");
        let s = Selection::new((0, 6), (1, 5));
        assert_eq!(s.text(p.screen()), "world\nsecond");
    }

    #[test]
    fn text_with_japanese() {
        let p = screen("日本語テスト");
        // 全角 1 文字は 2 セル。「本語」は 2〜5 列目
        let s = Selection::new((0, 2), (0, 5));
        assert_eq!(s.text(p.screen()), "本語");
    }

    #[test]
    fn word_selection() {
        let p = screen("ls -la /usr/local (x)");
        assert_eq!(word_at(p.screen(), 0, 9).text(p.screen()), "/usr/local");
        assert_eq!(word_at(p.screen(), 0, 0).text(p.screen()), "ls");
        assert_eq!(word_at(p.screen(), 0, 19).text(p.screen()), "x");
        // 空白の上ならそのセルだけ
        assert_eq!(word_at(p.screen(), 0, 2), Selection::new((0, 2), (0, 2)));
    }

    #[test]
    fn word_selection_japanese() {
        let p = screen("echo こんにちは 世界");
        // 「こんにちは」の右半分のセルをダブルクリックしても単語全体
        assert_eq!(word_at(p.screen(), 0, 8).text(p.screen()), "こんにちは");
    }
}
