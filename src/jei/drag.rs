//! Dragging an ingredient (JEI's "ghost ingredient drag"), with no game calls: when a press
//! becomes a drag, which slot box is under the pointer, and what a drop does.

/// How far (GUI pixels, either axis) the pointer moves with the button held before a press on
/// an ingredient becomes a drag; less is a click. JEI starts its drag on any movement off the
/// ingredient; a small dead zone keeps shaky clicks clicks.
pub const THRESHOLD: f32 = 4.0;

/// Whether a press at `start` has become a drag at `now`.
pub fn started(start: [f32; 2], now: [f32; 2]) -> bool {
    (now[0] - start[0]).abs() >= THRESHOLD || (now[1] - start[1]).abs() >= THRESHOLD
}

/// The menu slot whose box (`[x, y, 16, 16]`, as `MenuRef::slot_boxes` gives them) is under
/// `mouse`, counting the 1-pixel frame round it as vanilla's slot hover does. Hidden slots
/// (None) never match.
pub fn slot_at(boxes: &[Option<[f32; 4]>], mouse: [f32; 2]) -> Option<usize> {
    boxes.iter().position(|b| {
        b.is_some_and(|[x, y, w, h]| mouse[0] >= x - 1.0 && mouse[0] < x + w + 1.0 && mouse[1] >= y - 1.0 && mouse[1] < y + h + 1.0)
    })
}

/// Where a drag started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The ingredient list.
    List,
    /// The bookmark panel: the entry's position in the whole bookmark list.
    Bookmark(usize),
}

/// A slot under a drop, as the client reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotInfo {
    /// The slot's index in the open menu.
    pub menu_slot: usize,
    /// The player's inventory number when the slot shows the player's own inventory
    /// (`MenuSlotKind::Player`), else None (a chest's, a furnace's slot…).
    pub inventory: Option<u32>,
    /// Whether it holds nothing now.
    pub empty: bool,
}

/// What a drop does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drop {
    /// Bookmark the ingredient at this position of the bookmark list (front when None).
    Bookmark(Option<usize>),
    /// Move a bookmark to this position (a bookmark dropped back on the panel).
    Reorder { from: usize, to: usize },
    /// Cheat mode: give the item into this slot.
    GiveToSlot(SlotInfo),
    /// Nothing (dropped elsewhere; or on a slot without cheat mode, as JEI on vanilla slots).
    Nothing,
}

/// The drop rule. `bookmark_cell` is the bookmark position under the pointer when it is on the
/// bookmark panel (Some(None) on the panel but past its last entry); `slot` the menu slot under
/// it; `view_open` whether the recipe view covers the screen.
pub fn decide(source: Source, bookmark_cell: Option<Option<usize>>, slot: Option<SlotInfo>, cheat: bool, view_open: bool) -> Drop {
    if let Some(cell) = bookmark_cell {
        return match source {
            Source::List => Drop::Bookmark(cell),
            Source::Bookmark(from) => match cell {
                Some(to) if to != from => Drop::Reorder { from, to },
                // Past the last entry: to the end.
                None => Drop::Reorder { from, to: usize::MAX },
                Some(_) => Drop::Nothing,
            },
        };
    }
    match slot {
        Some(s) if cheat && !view_open => Drop::GiveToSlot(s),
        _ => Drop::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn press_becomes_a_drag_past_the_threshold() {
        assert!(!started([10.0, 10.0], [10.0, 10.0]));
        assert!(!started([10.0, 10.0], [13.0, 7.5]));
        assert!(started([10.0, 10.0], [14.0, 10.0]));
        assert!(started([10.0, 10.0], [10.0, 5.0]));
    }

    #[test]
    fn slot_boxes_under_the_pointer() {
        let boxes = vec![Some([8.0, 8.0, 16.0, 16.0]), None, Some([26.0, 8.0, 16.0, 16.0])];
        assert_eq!(slot_at(&boxes, [8.0, 8.0]), Some(0));
        assert_eq!(slot_at(&boxes, [7.0, 7.0]), Some(0), "the slot's frame counts");
        assert_eq!(slot_at(&boxes, [25.5, 10.0]), Some(2));
        assert_eq!(slot_at(&boxes, [30.0, 30.0]), None);
        assert_eq!(slot_at(&[None], [0.0, 0.0]), None, "hidden slots never match");
    }

    #[test]
    fn drop_rules() {
        let slot = SlotInfo { menu_slot: 12, inventory: Some(3), empty: true };
        // On the bookmark panel: bookmark (at the cell) from the list, reorder from bookmarks.
        assert_eq!(decide(Source::List, Some(Some(4)), None, false, false), Drop::Bookmark(Some(4)));
        assert_eq!(decide(Source::List, Some(None), Some(slot), true, false), Drop::Bookmark(None), "the panel wins over a slot");
        assert_eq!(decide(Source::Bookmark(2), Some(Some(0)), None, false, false), Drop::Reorder { from: 2, to: 0 });
        assert_eq!(decide(Source::Bookmark(2), Some(Some(2)), None, false, false), Drop::Nothing);
        assert_eq!(decide(Source::Bookmark(2), Some(None), None, false, false), Drop::Reorder { from: 2, to: usize::MAX });
        // On a slot: only in cheat mode, and not under the recipe view.
        assert_eq!(decide(Source::List, None, Some(slot), true, false), Drop::GiveToSlot(slot));
        assert_eq!(decide(Source::Bookmark(0), None, Some(slot), true, false), Drop::GiveToSlot(slot));
        assert_eq!(decide(Source::List, None, Some(slot), false, false), Drop::Nothing, "no cheat mode: nothing, as JEI");
        assert_eq!(decide(Source::List, None, Some(slot), true, true), Drop::Nothing);
        assert_eq!(decide(Source::List, None, None, true, false), Drop::Nothing);
    }
}
