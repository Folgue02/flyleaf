//! Deciding what a bar shows when there is not room for everything.

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Show {
    Full,
    /// Only its icon.
    Small,
    /// In the "more" menu at the end of the bar.
    Menu,
}

pub struct Part {
    /// Width with its name, and with only its icon.
    pub full: f32,
    pub small: f32,
    /// Whether it may move into the "more" menu.
    pub menu: bool,
}

/// How to show each part in `room`, with `gap` after each. `order` lists them
/// from the least important on: those lose their names first, and then their
/// place in the bar. `more` is the width of the button for the menu.
pub fn fit(parts: &[Part], order: &[usize], gap: f32, more: f32, room: f32) -> Vec<Show> {
    let mut show = vec![Show::Full; parts.len()];
    let fits = |show: &[Show]| {
        let width = |(part, show): (&Part, &Show)| match show {
            Show::Full => part.full + gap,
            Show::Small => part.small + gap,
            Show::Menu => 0.0,
        };
        let menu = if show.contains(&Show::Menu) { more + gap } else { 0.0 };
        parts.iter().zip(show).map(width).sum::<f32>() + menu <= room
    };
    for &i in order {
        if fits(&show) {
            return show;
        }
        show[i] = Show::Small;
    }
    for &i in order.iter().filter(|i| parts[**i].menu) {
        if fits(&show) {
            return show;
        }
        show[i] = Show::Menu;
    }
    show
}

#[cfg(test)]
mod tests {
    use super::{Part, Show::*, fit};

    #[test]
    fn gives_way_in_order() {
        let part = |menu| Part { full: 100.0, small: 30.0, menu };
        let parts = [part(true), part(true), part(false)];
        let show = |room| fit(&parts, &[1, 0, 2], 0.0, 30.0, room);
        assert_eq!(show(300.0), [Full, Full, Full]);
        assert_eq!(show(299.0), [Full, Small, Full]);
        assert_eq!(show(90.0), [Small, Small, Small]);
        // One alone in the menu saves nothing, so both go.
        assert_eq!(show(89.0), [Menu, Menu, Small]);
        assert_eq!(show(10.0), [Menu, Menu, Small]);
    }
}
