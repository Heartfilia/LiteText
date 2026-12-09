//! Explicit, bounded selection of external-diff lines. No IO or document mutation.
//!
//! Callers must compare with the default (exact) diff options: unchanged rows
//! always retain the left-hand bytes, even if a comparison ignored differences.
use crate::text_diff::Diff;

pub(crate) const MAX_RESULT_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
}

/// A cached working-result view. Each aligned source row maps to its emitted
/// half-open line range; excluded rows map to an empty range at that position.
/// If every row is excluded, `lines` is empty (joining still produces ""). An
/// actual retained empty/EOF line remains a mapped empty String, not a gap.
#[derive(Debug)]
pub struct Projection {
    pub lines: Vec<String>,
    pub rows: Vec<std::ops::Range<usize>>,
}

#[derive(Debug)]
pub(crate) struct Plan {
    /// Exact-side block summary. None means either custom or unresolved; use
    /// `unresolved()` rather than counting these entries to distinguish them.
    pub choices: Vec<Option<Side>>,
    rows: Vec<LineChoices>,
    blocks: Vec<std::ops::Range<usize>>,
    custom: Vec<bool>,
    valid: bool,
}

#[derive(Debug)]
struct LineChoices {
    // Snapshot the row mapping so a plan cannot silently use changed metadata.
    left: Option<usize>,
    right: Option<usize>,
    block: Option<usize>,
    keep_left: Option<bool>,
    keep_right: Option<bool>,
}

impl Plan {
    pub(crate) fn new(diff: &Diff) -> Self {
        let mut rows = Vec::with_capacity(diff.rows.len());
        let mut blocks: Vec<std::ops::Range<usize>> = Vec::new();
        let mut in_block = false;
        let mut valid = true;
        for (index, row) in diff.rows.iter().enumerate() {
            let block = if row.changed {
                if !in_block {
                    valid &= diff.changes.get(blocks.len()) == Some(&index);
                    blocks.push(index..index + 1);
                } else if let Some(block) = blocks.last_mut() {
                    block.end = index + 1;
                }
                in_block = true;
                Some(blocks.len() - 1)
            } else {
                in_block = false;
                None
            };
            rows.push(LineChoices {
                left: row.left,
                right: row.right,
                block,
                keep_left: None,
                keep_right: None,
            });
        }
        valid &= blocks.len() == diff.changes.len();
        Self {
            choices: vec![None; diff.changes.len()],
            rows,
            blocks,
            custom: vec![false; diff.changes.len()],
            valid,
        }
    }

    pub(crate) fn choose(&mut self, index: usize, side: Side) -> Result<(), &'static str> {
        if index >= self.choices.len() {
            return Err("invalid change index");
        }
        if !self.valid || self.blocks.len() != self.choices.len() {
            return Err("plan does not match diff");
        }
        self.set_block(index, side);
        Ok(())
    }

    pub(crate) fn choose_all(&mut self, side: Side) {
        if self.valid && self.blocks.len() == self.choices.len() {
            for index in 0..self.blocks.len() {
                self.set_block(index, side);
            }
        }
    }

    fn set_block(&mut self, index: usize, side: Side) {
        for row in &mut self.rows[self.blocks[index].clone()] {
            row.keep_left = row.left.map(|_| side == Side::Left);
            row.keep_right = row.right.map(|_| side == Side::Right);
        }
        self.choices[index] = Some(side);
        self.custom[index] = false;
    }

    pub(crate) fn unresolved(&self) -> usize {
        self.choices
            .iter()
            .enumerate()
            .filter(|(index, choice)| {
                choice.is_none() && !self.custom.get(*index).copied().unwrap_or(false)
            })
            .count()
    }

    /// None denotes an unchanged row, an absent side, an invalid row, or an
    /// unresolved block. Existing changed lines have independent keep masks.
    pub(crate) fn line_choice(&self, row: usize, side: Side) -> Option<bool> {
        let row = self.rows.get(row)?;
        let block = row.block?;
        let (number, keep) = match side {
            Side::Left => (row.left, row.keep_left),
            Side::Right => (row.right, row.keep_right),
        };
        number?;
        match self.choices.get(block)? {
            Some(chosen) => Some(*chosen == side),
            None if self.custom.get(block) == Some(&true) => keep,
            None => None,
        }
    }

    /// Bounds are inclusive display-row indexes, including context rows. Only
    /// actual changed lines on this side are targets. Validate before mutation.
    pub(crate) fn choose_range(
        &mut self,
        range: std::ops::RangeInclusive<usize>,
        side: Side,
        keep: bool,
    ) -> Result<(), &'static str> {
        let (start, end) = (*range.start(), *range.end());
        if start > end || end >= self.rows.len() {
            return Err("invalid row range");
        }
        if !self.valid
            || self.blocks.len() != self.choices.len()
            || self.custom.len() != self.choices.len()
        {
            return Err("plan does not match diff");
        }
        let mut touched = None;
        for index in start..=end {
            let row = &self.rows[index];
            let exists = match side {
                Side::Left => row.left.is_some(),
                Side::Right => row.right.is_some(),
            };
            let Some(block) = row.block.filter(|_| exists) else {
                continue;
            };
            if touched != Some(block) {
                if let Some(previous) = touched {
                    self.summarize(previous);
                }
                // A first line edit retains the complete working-side block,
                // then changes just the requested masks. It never discards
                // neighboring working lines merely to retain a disk line.
                if let Some(chosen) = self.choices[block] {
                    self.set_block(block, chosen);
                } else if !self.custom[block] {
                    self.set_block(block, Side::Left);
                }
                touched = Some(block);
            }
            match side {
                Side::Left => self.rows[index].keep_left = Some(keep),
                Side::Right => self.rows[index].keep_right = Some(keep),
            }
        }
        if let Some(block) = touched {
            self.summarize(block);
        }
        Ok(())
    }

    fn summarize(&mut self, block: usize) {
        let matches = |side| {
            self.rows[self.blocks[block].clone()].iter().all(|row| {
                row.keep_left == row.left.map(|_| side == Side::Left)
                    && row.keep_right == row.right.map(|_| side == Side::Right)
            })
        };
        self.choices[block] = if matches(Side::Left) {
            Some(Side::Left)
        } else if matches(Side::Right) {
            Some(Side::Right)
        } else {
            None
        };
        self.custom[block] = self.choices[block].is_none();
    }

    fn validate(&self, diff: &Diff) -> Result<(), &'static str> {
        if !self.valid
            || self.choices.len() != diff.changes.len()
            || self.blocks.len() != self.choices.len()
            || self.custom.len() != self.choices.len()
            || self.rows.len() != diff.rows.len()
        {
            return Err("plan does not match diff");
        }
        Ok(())
    }

    /// Project the current selection for UI caching without resolving anything.
    /// Only unresolved blocks use the left side; resolved custom masks remain
    /// authoritative. Call when inputs change, not once per render frame.
    pub(crate) fn projection(&self, diff: &Diff) -> Result<Projection, &'static str> {
        self.validate(diff)?;
        let (_, count) = self.output_size(diff, true)?;
        let mut projection = Projection {
            lines: Vec::with_capacity(count),
            rows: Vec::with_capacity(diff.rows.len()),
        };
        self.visit_rows(diff, true, |_, left, right| {
            let start = projection.lines.len();
            for line in [left, right].into_iter().flatten() {
                projection.lines.push(line.to_owned());
            }
            projection.rows.push(start..projection.lines.len());
            Ok(())
        })?;
        Ok(projection)
    }

    pub(crate) fn result(&self, diff: &Diff) -> Result<String, &'static str> {
        self.validate(diff)?;
        if self.unresolved() != 0 {
            return Err("unresolved changes");
        }
        let (bytes, _) = self.output_size(diff, false)?;
        let mut output = String::with_capacity(bytes);
        let mut emitted = false;
        self.visit_rows(diff, false, |_, left, right| {
            for line in [left, right].into_iter().flatten() {
                if emitted {
                    output.push('\n');
                }
                output.push_str(line);
                emitted = true;
            }
            Ok(())
        })?;
        Ok(output)
    }

    fn output_size(&self, diff: &Diff, default_left: bool) -> Result<(usize, usize), &'static str> {
        // Preflight the complete selection before allocating its output. Count
        // actual lines (including empty split sentinels), not nonempty strings.
        let mut bytes = 0usize;
        let mut count = 0usize;
        self.visit_rows(diff, default_left, |_, left, right| {
            for line in [left, right].into_iter().flatten() {
                bytes = bytes
                    .checked_add(usize::from(count > 0))
                    .and_then(|size| size.checked_add(line.len()))
                    .filter(|&size| size <= MAX_RESULT_BYTES)
                    .ok_or("result exceeds 4 MiB")?;
                count += 1;
            }
            Ok(())
        })?;
        Ok((bytes, count))
    }

    fn visit_rows(
        &self,
        diff: &Diff,
        default_left: bool,
        mut visit: impl FnMut(usize, Option<&str>, Option<&str>) -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        let mut blocks = 0;
        let mut in_block = false;
        for (index, row) in diff.rows.iter().enumerate() {
            let stored = &self.rows[index];
            if stored.left != row.left
                || stored.right != row.right
                || stored.block.is_some() != row.changed
            {
                return Err("plan does not match diff");
            }
            // Validate both sides, even an excluded line, before emitting bytes.
            let left = row
                .left
                .map(|number| diff.left.get(number).ok_or("invalid diff line index"))
                .transpose()?;
            let right = row
                .right
                .map(|number| diff.right.get(number).ok_or("invalid diff line index"))
                .transpose()?;
            if row.changed {
                if !in_block {
                    if diff.changes.get(blocks) != Some(&index) {
                        return Err("invalid diff change blocks");
                    }
                    blocks += 1;
                }
                in_block = true;
                if left.is_none() && right.is_none() {
                    return Err("invalid changed diff row");
                }
                // Preserve display-row order. A paired row that keeps both
                // sides emits its working line first, then its disk line.
                let block = stored.block.ok_or("plan does not match diff")?;
                let unresolved = self.choices[block].is_none() && !self.custom[block];
                let mut selected = [None, None];
                for (slot, (side, line)) in [(Side::Left, left), (Side::Right, right)]
                    .into_iter()
                    .enumerate()
                {
                    if let Some(line) = line {
                        let keep = match self.line_choice(index, side) {
                            Some(keep) => keep,
                            None if default_left && unresolved => side == Side::Left,
                            None => return Err("unresolved changes"),
                        };
                        if keep {
                            selected[slot] = Some(line.as_str());
                        }
                    }
                }
                visit(index, selected[0], selected[1])?;
            } else {
                in_block = false;
                let left = left.ok_or("invalid unchanged diff row")?;
                if right.is_none() {
                    return Err("invalid unchanged diff row");
                }
                visit(index, Some(left.as_str()), None)?;
            }
        }
        if blocks != diff.changes.len() {
            return Err("invalid diff change blocks");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text_diff::{Options, diff};

    fn compare(left: &str, right: &str) -> Diff {
        diff(left, right, Options::default()).unwrap()
    }

    fn assert_identity(diff: &Diff) {
        let mut plan = Plan::new(diff);
        for (side, expected) in [(Side::Left, &diff.left), (Side::Right, &diff.right)] {
            plan.choose_all(side);
            assert_eq!(plan.unresolved(), 0);
            assert_eq!(plan.result(diff).unwrap(), expected.join("\n"));
        }
    }

    #[test]
    fn every_side_reproduces_exact_input_bytes() {
        // Cross product covers insertions, deletions, replacements, empty text,
        // empty lines, EOF newline changes, CRLF/lone CR, and multibyte text.
        let inputs = [
            "",
            "\n",
            "\n\n",
            "a",
            "a\n",
            "a\n\n",
            "a\nb",
            "a\nx\nb",
            "x\na\nb\ny",
            "a\r\nb\r\n",
            "a\r\nb\r",
            "\r",
            "你好\n🦀\n終",
            "你好\n🌏\n終\n",
            " \t\n\0\n",
        ];
        for left in inputs {
            for right in inputs {
                assert_identity(&compare(left, right));
            }
        }
    }

    #[test]
    fn identical_text_needs_no_choices() {
        for text in ["", "\n", "same\r\n你好\n"] {
            let diff = compare(text, text);
            let plan = Plan::new(&diff);
            assert!(plan.choices.is_empty());
            assert_eq!(plan.unresolved(), 0);
            assert_eq!(plan.result(&diff).unwrap(), text);
        }
    }

    #[test]
    fn mixed_choices_preserve_separate_blocks_and_context() {
        let diff = compare(
            "start\nold α\nkeep one\ndelete\nkeep two\nend\n",
            "start\nnew 🦀\nkeep one\nkeep two\ninsert\nend\n",
        );
        assert_eq!(diff.changes.len(), 3);
        let mut plan = Plan::new(&diff);
        plan.choose(0, Side::Right).unwrap();
        plan.choose(1, Side::Left).unwrap();
        plan.choose(2, Side::Right).unwrap();
        assert_eq!(
            plan.result(&diff).unwrap(),
            "start\nnew 🦀\nkeep one\ndelete\nkeep two\ninsert\nend\n"
        );
        plan.choose(1, Side::Right).unwrap();
        plan.choose(2, Side::Left).unwrap();
        assert_eq!(
            plan.result(&diff).unwrap(),
            "start\nnew 🦀\nkeep one\nkeep two\nend\n"
        );
    }

    #[test]
    fn a_changed_group_selects_one_side_even_with_unpaired_rows() {
        for (left, right) in [
            ("start\na\nb\nc\nend", "start\nx\nend"),
            ("start\nx\nend", "start\na\nb\nc\nend"),
        ] {
            let diff = compare(left, right);
            assert_eq!(diff.changes.len(), 1);
            assert_identity(&diff);
        }
    }

    #[test]
    fn changes_start_unresolved_and_must_all_be_explicit() {
        let diff = compare("a\nold\nb\nold end", "a\nnew\nb\nnew end");
        let mut plan = Plan::new(&diff);
        assert_eq!(plan.choices, vec![None, None]);
        assert_eq!(plan.unresolved(), 2);
        assert_eq!(plan.result(&diff), Err("unresolved changes"));
        plan.choose(0, Side::Left).unwrap();
        assert_eq!(plan.unresolved(), 1);
        assert_eq!(plan.result(&diff), Err("unresolved changes"));
        plan.choose_all(Side::Right);
        assert_eq!(plan.result(&diff).unwrap(), diff.right.join("\n"));
        plan.choices[1] = None;
        assert_eq!(plan.result(&diff), Err("unresolved changes"));
    }

    fn row_for(diff: &Diff, side: Side, number: usize) -> usize {
        diff.rows
            .iter()
            .position(|row| {
                row.changed
                    && match side {
                        Side::Left => row.left == Some(number),
                        Side::Right => row.right == Some(number),
                    }
            })
            .unwrap()
    }

    fn masks(plan: &Plan) -> Vec<(Option<bool>, Option<bool>)> {
        (0..plan.rows.len())
            .map(|row| {
                (
                    plan.line_choice(row, Side::Left),
                    plan.line_choice(row, Side::Right),
                )
            })
            .collect()
    }

    #[test]
    fn range_side_identities_preserve_split_join_bytes() {
        let inputs = [
            "",
            "\n",
            "\n\n",
            "a",
            "a\n",
            "a\nb",
            "a\r\nb\r\n",
            "你好\n🦀\n終",
            "你好\n🌏\n終\n",
        ];
        for left in inputs {
            for right in inputs {
                let diff = compare(left, right);
                for (side, expected) in [(Side::Left, left), (Side::Right, right)] {
                    let mut plan = Plan::new(&diff);
                    let end = diff.rows.len() - 1;
                    // Start from the opposite exact selection. A range may
                    // touch only absent rows, so resolve everything first.
                    let opposite = if side == Side::Left {
                        Side::Right
                    } else {
                        Side::Left
                    };
                    plan.choose_all(opposite);
                    plan.choose_range(0..=end, side, true).unwrap();
                    plan.choose_range(0..=end, opposite, false).unwrap();
                    assert_eq!(plan.unresolved(), 0);
                    assert_eq!(plan.result(&diff).unwrap(), expected);
                }
            }
        }
    }

    #[test]
    fn mixed_lines_in_one_block_are_independent_and_in_display_order() {
        let diff = compare(
            "start\nold α\nold β\nold γ\nend\n",
            "start\nnew 🦀\nnew 🌏\nnew 終\nend\n",
        );
        assert_eq!(diff.changes.len(), 1);
        let mut plan = Plan::new(&diff);
        let old_middle = row_for(&diff, Side::Left, 2);
        let new_first = row_for(&diff, Side::Right, 1);
        let new_last = row_for(&diff, Side::Right, 3);
        assert_eq!(plan.line_choice(old_middle, Side::Left), None);
        plan.choose_range(old_middle..=old_middle, Side::Left, false)
            .unwrap();
        plan.choose_range(new_first..=new_first, Side::Right, true)
            .unwrap();
        plan.choose_range(new_last..=new_last, Side::Right, true)
            .unwrap();
        assert_eq!(plan.choices, vec![None]);
        assert_eq!(plan.unresolved(), 0);
        assert_eq!(plan.line_choice(old_middle, Side::Left), Some(false));
        assert_eq!(plan.line_choice(new_first, Side::Right), Some(true));
        assert_eq!(
            plan.result(&diff).unwrap(),
            "start\nold α\nnew 🦀\nold γ\nnew 終\nend\n"
        );
    }

    #[test]
    fn first_disk_line_click_seeds_working_lines_and_only_touched_block() {
        let diff = compare("old a\nold b\ncontext\nold c", "new a\ncontext\nnew c");
        assert_eq!(diff.changes.len(), 2);
        let mut plan = Plan::new(&diff);
        let disk = row_for(&diff, Side::Right, 0);
        plan.choose_range(disk..=disk, Side::Right, true).unwrap();
        assert_eq!(plan.unresolved(), 1);
        assert_eq!(plan.choices, vec![None, None]);
        for number in 0..=1 {
            assert_eq!(
                plan.line_choice(row_for(&diff, Side::Left, number), Side::Left),
                Some(true)
            );
        }
        assert_eq!(
            plan.line_choice(row_for(&diff, Side::Right, 2), Side::Right),
            None
        );
        plan.choose(1, Side::Left).unwrap();
        assert_eq!(
            plan.result(&diff).unwrap(),
            "old a\nnew a\nold b\ncontext\nold c"
        );
    }

    #[test]
    fn custom_blocks_stay_resolved_and_are_not_reseeded() {
        let diff = compare("old a\nold b", "new a\nnew b");
        let mut plan = Plan::new(&diff);
        let last = diff.rows.len() - 1;
        plan.choose_range(0..=last, Side::Left, false).unwrap();
        assert_eq!(plan.choices, vec![None]);
        assert_eq!(plan.unresolved(), 0);
        assert_eq!(plan.result(&diff).unwrap(), "");
        let row = row_for(&diff, Side::Right, 1);
        plan.choose_range(row..=row, Side::Right, true).unwrap();
        assert_eq!(plan.unresolved(), 0);
        assert_eq!(plan.result(&diff).unwrap(), "new b");
        assert_eq!(plan.choices, vec![None]);
        assert_eq!(plan.line_choice(0, Side::Left), Some(false));
        plan.choose_range(0..=last, Side::Right, true).unwrap();
        assert_eq!(plan.choices, vec![Some(Side::Right)]);
        assert_eq!(plan.result(&diff).unwrap(), "new a\nnew b");
    }

    #[test]
    fn block_and_all_choices_override_custom_line_masks() {
        let diff = compare("old a\ncontext\nold b", "new a\ncontext\nnew b");
        let mut plan = Plan::new(&diff);
        plan.choose_range(0..=diff.rows.len() - 1, Side::Right, true)
            .unwrap();
        assert_eq!(plan.choices, vec![None, None]);
        assert_eq!(plan.unresolved(), 0);
        plan.choose(0, Side::Right).unwrap();
        assert_eq!(plan.choices, vec![Some(Side::Right), None]);
        assert_eq!(plan.result(&diff).unwrap(), "new a\ncontext\nold b\nnew b");
        for side in [Side::Left, Side::Right] {
            plan.choose_all(side);
            assert_eq!(plan.choices, vec![Some(side), Some(side)]);
            assert_eq!(plan.unresolved(), 0);
            assert_eq!(
                plan.result(&diff).unwrap(),
                if side == Side::Left {
                    &diff.left
                } else {
                    &diff.right
                }
                .join("\n")
            );
        }
    }

    #[test]
    fn range_crosses_context_but_never_edits_context() {
        let diff = compare(
            "head\r\nold a\r\ncontext\r\nold b\r\ntail\r\n",
            "head\r\nnew a\r\ncontext\r\nnew b\r\ntail\r\n",
        );
        let mut plan = Plan::new(&diff);
        plan.choose_range(0..=diff.rows.len() - 1, Side::Right, true)
            .unwrap();
        assert_eq!(plan.unresolved(), 0);
        assert_eq!(
            plan.result(&diff).unwrap(),
            "head\r\nold a\r\nnew a\r\ncontext\r\nold b\r\nnew b\r\ntail\r\n"
        );
        for (index, row) in diff.rows.iter().enumerate().filter(|(_, row)| !row.changed) {
            assert_eq!(plan.line_choice(index, Side::Left), None);
            assert_eq!(plan.line_choice(index, Side::Right), None);
            assert!(row.left.is_some());
        }
        // The two boundary context rows alone must not resolve either block.
        let mut plan = Plan::new(&diff);
        plan.choose_range(0..=0, Side::Left, false).unwrap();
        let last = diff.rows.len() - 1;
        plan.choose_range(last..=last, Side::Right, true).unwrap();
        assert_eq!(plan.unresolved(), 2);
        assert!(masks(&plan).iter().all(|mask| *mask == (None, None)));
    }

    #[test]
    fn invalid_and_reversed_ranges_are_atomic_even_for_custom_blocks() {
        let diff = compare("old a\ncontext\nold b", "new a\ncontext\nnew b");
        let mut plan = Plan::new(&diff);
        plan.choose_range(0..=0, Side::Right, true).unwrap();
        let before = masks(&plan);
        let choices = plan.choices.clone();
        for (start, end) in [
            (1, 0),
            (0, diff.rows.len()),
            (0, usize::MAX),
            (usize::MAX, usize::MAX),
        ] {
            assert_eq!(
                plan.choose_range(start..=end, Side::Left, false),
                Err("invalid row range")
            );
            assert_eq!(masks(&plan), before);
            assert_eq!(plan.choices, choices);
            assert_eq!(plan.unresolved(), 1);
        }
        assert_eq!(plan.line_choice(usize::MAX, Side::Left), None);
    }

    #[test]
    fn absent_changed_side_is_a_no_op_and_returns_no_choice() {
        for (left, right, missing) in [
            ("start\nend", "start\n🦀\nend", Side::Left),
            ("start\n🦀\nend", "start\nend", Side::Right),
        ] {
            let diff = compare(left, right);
            let row = diff.changes[0];
            let mut plan = Plan::new(&diff);
            plan.choose_range(row..=row, missing, true).unwrap();
            assert_eq!(plan.unresolved(), 1);
            assert_eq!(plan.line_choice(row, missing), None);
            assert_eq!(plan.choices, vec![None]);
        }
    }

    #[test]
    fn exclude_all_changed_lines_preserves_context_or_empty_result() {
        for (left, right, expected) in [
            ("old α\nold β", "new 🦀\nnew 🌏", ""),
            ("head\nold\ntail\n", "head\nnew\ntail\n", "head\ntail\n"),
            ("head\n", "head\n🦀\n", "head\n"),
            ("head\n🦀\n", "head\n", "head\n"),
            ("head", "head\n", "head"),
            ("head\n", "head", "head"),
        ] {
            let diff = compare(left, right);
            let mut plan = Plan::new(&diff);
            plan.choose_all(Side::Left);
            for side in [Side::Left, Side::Right] {
                plan.choose_range(0..=diff.rows.len() - 1, side, false)
                    .unwrap();
            }
            assert_eq!(plan.unresolved(), 0);
            assert_eq!(plan.result(&diff).unwrap(), expected);
        }
    }

    #[test]
    fn unchanged_bytes_always_come_from_left_even_with_ignored_options() {
        let diff = diff(
            "same\r\nold\r\n",
            "same\nnew\n",
            Options {
                ignore_line_endings: true,
                ..Options::default()
            },
        )
        .unwrap();
        let mut plan = Plan::new(&diff);
        plan.choose_all(Side::Right);
        assert_eq!(plan.result(&diff).unwrap(), "same\r\nnew\n");
    }

    #[test]
    fn invalid_choice_index_is_rejected_without_changing_plan() {
        let diff = compare("left", "right");
        let mut plan = Plan::new(&diff);
        assert!(plan.choose(1, Side::Left).is_err());
        assert!(plan.choose(usize::MAX, Side::Right).is_err());
        assert_eq!(plan.choices, vec![None]);
    }

    #[test]
    fn wrong_number_of_choices_is_rejected_instead_of_panicking() {
        let diff = compare("left", "right");
        for choices in [vec![], vec![Some(Side::Left), Some(Side::Right)]] {
            let mut plan = Plan::new(&diff);
            plan.choices = choices;
            assert_eq!(plan.result(&diff), Err("plan does not match diff"));
        }
        let other_diff = compare("same", "same");
        assert_eq!(
            Plan::new(&other_diff).result(&diff),
            Err("plan does not match diff")
        );
    }

    #[test]
    fn malformed_diff_metadata_is_rejected_without_indexing_panics() {
        let mut diff = compare("left", "right");
        let mut plan = Plan::new(&diff);
        plan.choose_all(Side::Left);
        diff.changes[0] = usize::MAX;
        assert!(plan.result(&diff).is_err());
        diff.changes[0] = 0;
        diff.rows[0].left = Some(usize::MAX);
        assert!(plan.result(&diff).is_err());

        let mut diff = compare("same", "same");
        let plan = Plan::new(&diff);
        diff.rows[0].left = None;
        assert!(plan.result(&diff).is_err());
    }

    #[test]
    fn coarse_replacements_retain_exact_side_bytes() {
        let left = "a\nb\n".repeat(1_000);
        let right = "c\nd\n".repeat(1_000);
        let diff = compare(&left, &right);
        assert!(diff.coarse);
        assert_eq!(diff.changes.len(), 1);
        assert_identity(&diff);
    }

    #[test]
    fn result_byte_limit_is_inclusive_and_counts_utf8() {
        let at_limit = "é".repeat(MAX_RESULT_BYTES / 2);
        let diff = compare("", &at_limit);
        let mut plan = Plan::new(&diff);
        plan.choose_all(Side::Right);
        assert_eq!(plan.result(&diff).unwrap(), at_limit);

        let above_limit = format!("{at_limit}x");
        let diff = compare("", &above_limit);
        let mut plan = Plan::new(&diff);
        plan.choose_all(Side::Right);
        assert_eq!(plan.result(&diff), Err("result exceeds 4 MiB"));
        plan.choose_all(Side::Left);
        assert_eq!(plan.result(&diff).unwrap(), "");
    }

    #[test]
    fn byte_limit_counts_join_separators_and_empty_eof_sentinel() {
        let text = format!("{}\n", "x".repeat(MAX_RESULT_BYTES - 1));
        let diff = compare("", &text);
        let mut plan = Plan::new(&diff);
        plan.choose_all(Side::Right);
        assert_eq!(plan.result(&diff).unwrap(), text);

        let diff = compare("", &(text + "\n"));
        let mut plan = Plan::new(&diff);
        plan.choose_all(Side::Right);
        assert_eq!(plan.result(&diff), Err("result exceeds 4 MiB"));
    }

    #[test]
    fn projection_defaults_only_unresolved_blocks_without_resolving_them() {
        let diff = compare("old a\ncontext\nold b", "new a\ncontext\nnew b");
        let mut plan = Plan::new(&diff);
        plan.choose(1, Side::Right).unwrap();
        let before = masks(&plan);
        let choices = plan.choices.clone();
        let projection = plan.projection(&diff).unwrap();
        assert_eq!(projection.lines.join("\n"), "old a\ncontext\nnew b");
        assert_eq!(projection.rows, vec![0..1, 1..2, 2..3]);
        assert_eq!(plan.unresolved(), 1);
        assert_eq!(plan.choices, choices);
        assert_eq!(masks(&plan), before);
        assert_eq!(plan.result(&diff), Err("unresolved changes"));
        let diff = compare("head\ntail\n", "head\ninserted\ntail\n");
        let plan = Plan::new(&diff);
        let projection = plan.projection(&diff).unwrap();
        assert_eq!(projection.lines, ["head", "tail", ""]);
        assert_eq!(projection.rows, vec![0..1, 1..1, 1..2, 2..3]);
        assert_eq!(plan.unresolved(), 1);
    }

    #[test]
    fn projection_maps_mixed_paired_excluded_and_absent_lines() {
        let diff = compare("head\na\nb\nc\nd\ntail", "head\nx\ny\nz\ntail");
        let mut plan = Plan::new(&diff);
        plan.choose_range(1..=1, Side::Right, true).unwrap();
        plan.choose_range(2..=2, Side::Left, false).unwrap();
        plan.choose_range(3..=3, Side::Left, false).unwrap();
        plan.choose_range(3..=3, Side::Right, true).unwrap();
        let projection = plan.projection(&diff).unwrap();
        assert_eq!(projection.lines, ["head", "a", "x", "z", "d", "tail"]);
        assert_eq!(projection.rows, vec![0..1, 1..3, 3..3, 3..4, 4..5, 5..6]);
        assert_eq!(projection.lines.join("\n"), plan.result(&diff).unwrap());
        assert_eq!(plan.choices, [None]);
        assert_eq!(plan.unresolved(), 0);
    }

    #[test]
    fn projection_empty_result_distinguishes_exclusion_from_retained_empty_line() {
        let diff = compare("left", "right");
        let mut plan = Plan::new(&diff);
        plan.choose_range(0..=0, Side::Left, false).unwrap();
        let projection = plan.projection(&diff).unwrap();
        assert!(projection.lines.is_empty());
        assert_eq!(projection.rows, vec![0..0]);
        assert_eq!(projection.lines.join("\n"), "");
        let diff = compare("", "");
        let projection = Plan::new(&diff).projection(&diff).unwrap();
        assert_eq!(projection.lines, [""]);
        assert_eq!(projection.rows, vec![0..1]);
        assert_eq!(projection.lines.join("\n"), "");
    }

    #[test]
    fn projection_preserves_empty_eof_crlf_unicode_and_exact_side_identities() {
        let inputs = [
            "",
            "\n",
            "a",
            "a\n",
            "a\n\n",
            "你好\r\n🦀\r\n",
            "你好\n🌏\n終",
        ];
        for left in inputs {
            for right in inputs {
                let diff = compare(left, right);
                let mut plan = Plan::new(&diff);
                for (side, expected) in [(Side::Left, left), (Side::Right, right)] {
                    plan.choose_all(side);
                    let projection = plan.projection(&diff).unwrap();
                    assert_eq!(projection.lines.join("\n"), expected);
                    assert_eq!(projection.lines.join("\n"), plan.result(&diff).unwrap());
                    assert_eq!(projection.rows.len(), diff.rows.len());
                    let mut next = 0;
                    for (row, range) in diff.rows.iter().zip(&projection.rows) {
                        assert_eq!(range.start, next);
                        let exists = if side == Side::Left {
                            row.left
                        } else {
                            row.right
                        };
                        assert_eq!(range.len(), usize::from(exists.is_some()));
                        next = range.end;
                    }
                    assert_eq!(next, projection.lines.len());
                }
            }
        }
    }

    #[test]
    fn projection_rejects_invalid_metadata_even_on_excluded_sides() {
        let mut diff = compare("left", "right");
        let plan = Plan::new(&diff);
        diff.rows[0].right = Some(usize::MAX);
        assert_eq!(
            plan.projection(&diff).err(),
            Some("plan does not match diff")
        );
        let mut plan = Plan::new(&diff);
        plan.choose_all(Side::Left);
        assert_eq!(
            plan.projection(&diff).err(),
            Some("invalid diff line index")
        );
        diff.rows[0].right = Some(0);
        assert_eq!(
            plan.projection(&diff).err(),
            Some("plan does not match diff")
        );
        let diff = compare("left", "right");
        plan = Plan::new(&diff);
        plan.choices.clear();
        assert_eq!(
            plan.projection(&diff).err(),
            Some("plan does not match diff")
        );
        let mut diff = compare("left", "right");
        let plan = Plan::new(&diff);
        diff.changes[0] = usize::MAX;
        assert_eq!(
            plan.projection(&diff).err(),
            Some("invalid diff change blocks")
        );
    }

    #[test]
    fn projection_byte_limit_matches_result_including_unresolved_and_eof() {
        let at_limit = format!("{}\n", "é".repeat((MAX_RESULT_BYTES - 2) / 2));
        let diff = compare(&at_limit, "other");
        let plan = Plan::new(&diff);
        assert_eq!(plan.projection(&diff).unwrap().lines.join("\n"), at_limit);
        assert_eq!(plan.unresolved(), 1);
        let at_limit = "é".repeat(MAX_RESULT_BYTES / 2);
        let diff = compare(&at_limit, "other");
        let mut plan = Plan::new(&diff);
        assert_eq!(plan.projection(&diff).unwrap().lines.join("\n"), at_limit);
        // Keeping both versions exceeds the same byte limit as final result.
        plan.choose_range(0..=0, Side::Right, true).unwrap();
        assert_eq!(plan.projection(&diff).err(), Some("result exceeds 4 MiB"));
        assert_eq!(plan.result(&diff), Err("result exceeds 4 MiB"));
        let diff = compare(&(at_limit + "\n"), "other");
        assert_eq!(
            Plan::new(&diff).projection(&diff).err(),
            Some("result exceeds 4 MiB")
        );
    }

    #[test]
    fn mixed_result_is_bounded_even_when_each_source_fits() {
        let large = "x".repeat(MAX_RESULT_BYTES / 2);
        let left = format!("{large}\ncontext\n");
        let right = format!("context\n{large}\n");
        assert!(left.len() < MAX_RESULT_BYTES);
        assert!(right.len() < MAX_RESULT_BYTES);
        let diff = compare(&left, &right);
        assert_eq!(diff.changes.len(), 2);
        let mut plan = Plan::new(&diff);
        plan.choose(0, Side::Left).unwrap();
        plan.choose(1, Side::Right).unwrap();
        assert_eq!(plan.result(&diff), Err("result exceeds 4 MiB"));
    }
}
