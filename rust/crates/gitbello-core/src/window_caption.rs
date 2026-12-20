//! Where gitbello's own title row is the window's title bar (Windows), which
//! caption a point of the client area falls in: the title row's drag area,
//! the empty space after the tabs, or neither (gdext's frame hook asks).

/// Which caption holds a point of the client area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caption {
    /// Neither: the client's own.
    None,
    /// The title row's drag area (a right-click opens the system menu).
    Drag,
    /// The empty space after the tabs (a right-click opens the app's menu).
    Tabs,
}

/// Which caption holds client point (`x`, `y`), given the drag area and the
/// tab row's empty space as left, top, right, bottom (right and bottom
/// outside); an empty rectangle holds nothing.
pub fn caption_at(x: i32, y: i32, drag: [i32; 4], tabs: [i32; 4]) -> Caption {
    let inside = |r: [i32; 4]| x >= r[0] && x < r[2] && y >= r[1] && y < r[3];
    if inside(drag) {
        Caption::Drag
    } else if inside(tabs) {
        Caption::Tabs
    } else {
        Caption::None
    }
}

#[cfg(test)]
mod tests {
    use super::{caption_at, Caption};

    #[test]
    fn caption_at_tells_the_drag_area_from_the_tab_row() {
        let drag = [200, 0, 800, 30];
        let tabs = [400, 30, 1000, 64];
        assert_eq!(
            caption_at(200, 0, drag, tabs),
            Caption::Drag,
            "edges are in"
        );
        assert_eq!(caption_at(799, 29, drag, tabs), Caption::Drag);
        assert_eq!(
            caption_at(800, 10, drag, tabs),
            Caption::None,
            "right edge is out"
        );
        assert_eq!(
            caption_at(500, 30, drag, tabs),
            Caption::Tabs,
            "the next row is the tabs'"
        );
        assert_eq!(
            caption_at(399, 40, drag, tabs),
            Caption::None,
            "the tabs and + stay the client's"
        );
        assert_eq!(caption_at(999, 63, drag, tabs), Caption::Tabs);
        assert_eq!(
            caption_at(500, 64, drag, tabs),
            Caption::None,
            "below the tab row"
        );
        assert_eq!(
            caption_at(500, 40, drag, [0; 4]),
            Caption::None,
            "no tab space (tabs overflow)"
        );
    }
}
