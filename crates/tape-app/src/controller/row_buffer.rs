use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RowPage<T> {
    pub(crate) range: Range<usize>,
    rows: Vec<T>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WindowedRowBuffer<T> {
    pub(crate) total_count: usize,
    page_len: usize,
    max_pages: usize,
    pages: Vec<RowPage<T>>,
    recent_requests: Vec<Range<usize>>,
}

impl<T> Default for WindowedRowBuffer<T> {
    fn default() -> Self {
        Self {
            total_count: 0,
            page_len: 1,
            max_pages: 0,
            pages: Vec::new(),
            recent_requests: Vec::new(),
        }
    }
}

impl<T> WindowedRowBuffer<T> {
    pub(crate) fn configure(&mut self, total_count: usize, page_len: usize, max_pages: usize) {
        let page_len = page_len.max(1);
        let max_pages = max_pages.max(1);
        if self.total_count != total_count
            || self.page_len != page_len
            || self.max_pages != max_pages
        {
            self.pages.clear();
        }
        self.total_count = total_count;
        self.page_len = page_len;
        self.max_pages = max_pages;
    }

    pub(crate) fn clear(&mut self) {
        self.total_count = 0;
        self.pages.clear();
        self.recent_requests.clear();
    }

    pub(crate) fn record_request(&mut self, range: Range<usize>) {
        if self.recent_requests.last() == Some(&range) {
            return;
        }
        self.recent_requests.push(range);
        if self.recent_requests.len() > 3 {
            self.recent_requests.remove(0);
        }
    }

    pub(crate) fn scroll_direction(&self) -> ScrollDirection {
        let Some(current) = self.recent_requests.last() else {
            return ScrollDirection::None;
        };
        let Some(previous) = self
            .recent_requests
            .iter()
            .rev()
            .skip(1)
            .find(|range| *range != current)
        else {
            return ScrollDirection::None;
        };

        match current.start.cmp(&previous.start) {
            std::cmp::Ordering::Greater => ScrollDirection::Forward,
            std::cmp::Ordering::Less => ScrollDirection::Backward,
            std::cmp::Ordering::Equal => match current.end.cmp(&previous.end) {
                std::cmp::Ordering::Greater => ScrollDirection::Forward,
                std::cmp::Ordering::Less => ScrollDirection::Backward,
                std::cmp::Ordering::Equal => ScrollDirection::None,
            },
        }
    }

    pub(crate) fn covered_range(&self) -> Range<usize> {
        let Some(start) = self.pages.iter().map(|page| page.range.start).min() else {
            return 0..0;
        };
        let end = self
            .pages
            .iter()
            .map(|page| page.range.end)
            .max()
            .unwrap_or(start);
        start..end
    }

    pub(crate) fn page_ranges(&self) -> Vec<Range<usize>> {
        let mut ranges = self
            .pages
            .iter()
            .map(|page| page.range.clone())
            .collect::<Vec<_>>();
        ranges.sort_by_key(|range| range.start);
        ranges
    }

    #[cfg(test)]
    pub(crate) fn row_count(&self) -> usize {
        self.pages.iter().map(|page| page.rows.len()).sum()
    }

    pub(crate) fn desired_page_ranges(&self, range: &Range<usize>) -> Vec<Range<usize>> {
        let mut ranges = self.page_ranges_covering(range);
        match self.scroll_direction() {
            ScrollDirection::Forward | ScrollDirection::None => {
                if let Some(edge_range) = ranges.last()
                    && should_read_ahead_forward(range, edge_range)
                    && let Some(next) = self.next_page_range(edge_range)
                {
                    push_unique_range(&mut ranges, next);
                }
            }
            ScrollDirection::Backward => {
                if let Some(edge_range) = ranges.first()
                    && should_read_ahead_backward(range, edge_range)
                    && let Some(previous) = self.previous_page_range(edge_range)
                {
                    ranges.insert(0, previous);
                }
            }
        }
        ranges
    }

    pub(crate) fn has_range(&self, range: &Range<usize>) -> bool {
        self.page_ranges_covering(range)
            .iter()
            .all(|required| self.pages.iter().any(|page| page.range == *required))
    }

    pub(crate) fn missing_page_ranges(&self, ranges: &[Range<usize>]) -> Vec<Range<usize>> {
        ranges
            .iter()
            .filter(|range| !self.pages.iter().any(|page| page.range == **range))
            .cloned()
            .collect()
    }

    pub(crate) fn insert_page(&mut self, range: Range<usize>, rows: Vec<T>) {
        if let Some(page) = self.pages.iter_mut().find(|page| page.range == range) {
            page.rows = rows;
            return;
        }
        self.pages.push(RowPage { range, rows });
        self.pages.sort_by_key(|page| page.range.start);
    }

    pub(crate) fn prune_around(&mut self, range: &Range<usize>) {
        if self.pages.len() <= self.max_pages {
            return;
        }

        let direction = self.scroll_direction();
        let midpoint = range.start.saturating_add(range.len() / 2);
        self.pages.sort_by_key(|page| {
            let keep_bias = if range_overlaps(&page.range, range) {
                0
            } else {
                1
            };
            let direction_bias = match direction {
                ScrollDirection::Forward if page.range.end <= range.start => 1,
                ScrollDirection::Backward if page.range.start >= range.end => 1,
                _ => 0,
            };
            let page_midpoint = page.range.start.saturating_add(page.range.len() / 2);
            (
                keep_bias,
                direction_bias,
                page_midpoint.abs_diff(midpoint),
                page.range.start,
            )
        });
        self.pages.truncate(self.max_pages);
        self.pages.sort_by_key(|page| page.range.start);
    }

    fn page_ranges_covering(&self, range: &Range<usize>) -> Vec<Range<usize>> {
        if self.total_count == 0 || range.is_empty() {
            return Vec::new();
        }

        let start = range.start.min(self.total_count.saturating_sub(1));
        let end = range.end.max(start.saturating_add(1)).min(self.total_count);
        let mut page_start = (start / self.page_len) * self.page_len;
        let mut ranges = Vec::new();
        while page_start < end {
            ranges.push(self.page_range_from_start(page_start));
            page_start = page_start.saturating_add(self.page_len);
        }
        ranges
    }

    fn page_range_from_start(&self, start: usize) -> Range<usize> {
        let start = start.min(self.total_count);
        let end = start.saturating_add(self.page_len).min(self.total_count);
        start..end
    }

    fn next_page_range(&self, range: &Range<usize>) -> Option<Range<usize>> {
        if range.end >= self.total_count {
            None
        } else {
            Some(self.page_range_from_start(range.end))
        }
    }

    fn previous_page_range(&self, range: &Range<usize>) -> Option<Range<usize>> {
        if range.start == 0 {
            None
        } else {
            let start = range.start.saturating_sub(self.page_len);
            Some(self.page_range_from_start(start))
        }
    }
}

impl<T: Clone> WindowedRowBuffer<T> {
    pub(crate) fn rows_for_range(&self, range: &Range<usize>) -> Option<Vec<T>> {
        if range.is_empty() {
            return Some(Vec::new());
        }

        let mut rows = Vec::with_capacity(range.len());
        let required = self.page_ranges_covering(range);
        for required_range in required {
            let page = self
                .pages
                .iter()
                .find(|page| page.range == required_range)?;
            let start = range.start.max(page.range.start) - page.range.start;
            let end = range.end.min(page.range.end) - page.range.start;
            rows.extend_from_slice(&page.rows[start..end]);
        }
        Some(rows)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScrollDirection {
    Backward,
    Forward,
    None,
}

fn push_unique_range(ranges: &mut Vec<Range<usize>>, range: Range<usize>) {
    if !ranges.iter().any(|existing| *existing == range) {
        ranges.push(range);
    }
}

fn range_overlaps(left: &Range<usize>, right: &Range<usize>) -> bool {
    left.start < right.end && right.start < left.end
}

fn should_read_ahead_forward(requested: &Range<usize>, edge_page: &Range<usize>) -> bool {
    requested.end >= edge_page.start.saturating_add(edge_page.len() / 2)
}

fn should_read_ahead_backward(requested: &Range<usize>, edge_page: &Range<usize>) -> bool {
    requested.start <= edge_page.start.saturating_add(edge_page.len() / 2)
}
