//! Automix as the window shows it: a button that says its name where the music is steered,
//! the same over a list that can be mixed, and a row in the settings. The mixing itself is
//! the engine's.

use super::*;

/// The play bar's middle has room beside its buttons from here on. Narrower, the word joins
/// their row.
const BESIDE_AT: f32 = 420.;

/// What the settings say of it.
pub(super) const ABOUT: &str = "Where two songs fit, the beat of one runs into the beat of the next. Records stay as they were made.";

/// Whether a list is one to be mixed: a record is played as it was made.
pub(super) fn mixes(page: &Page) -> bool {
    match page {
        Page::Queue | Page::Liked | Page::Library | Page::Playlist(_) => true,
        Page::Remote(id) => !id.starts_with("UC") && !id.starts_with("MPRE"),
        _ => false,
    }
}

impl PlayerApp {
    pub(super) fn turn_automix(&mut self, cx: &mut Context<Self>) {
        self.settings.automix = !self.settings.automix;
        self.apply_audio(cx);
        self.say(
            if self.settings.automix { "Automix is on, for this list and everything else that plays." } else { "Automix is off." },
            ToastKind::Info,
            cx,
        );
    }

    /// The word in the play bar: filled while it is on, an outline while it is not.
    fn automix_word(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let on = self.settings.automix;
        div()
            .id("automix")
            .flex_none()
            .h(px(26.))
            .px(px(10.))
            .flex()
            .items_center()
            .rounded_full()
            .border_1()
            .cursor_pointer()
            .text_size(desktop::fs(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .when(on, |b| b.bg(self.accent()).border_color(self.accent()).text_color(self.on_accent()))
            .when(!on, |b| {
                b.border_color(self.foreground().opacity(0.25))
                    .text_color(self.foreground().opacity(0.7))
                    .hover(|b| b.bg(self.foreground().opacity(crate::theme::HOVER_STATE)))
            })
            .child("Automix")
            .tooltip(move |window, cx| {
                gpui_component::tooltip::Tooltip::new(if on { "Automix is on: songs run into each other" } else { "Automix is off" }).build(window, cx)
            })
            .on_click(cx.listener(|this, _, _, cx| this.turn_automix(cx)))
    }

    /// The word at the end of the bar's buttons, which stay in the middle where they can.
    pub(super) fn automix_in_bar(&self, center: f32, cx: &mut Context<Self>) -> AnyElement {
        let word = self.automix_word(cx);
        if center >= BESIDE_AT {
            div().absolute().top_0().right_0().h_full().flex().items_center().child(word).into_any_element()
        } else {
            word.into_any_element()
        }
    }

    /// The same over a list, in the words its other buttons use.
    pub(super) fn automix_over_list(&self, cx: &mut Context<Self>) -> Button {
        let on = self.settings.automix;
        Button::new("list-automix")
            .ghost()
            .selected(on)
            .icon(icon("mix"))
            .label(if on { "Automix on" } else { "Automix off" })
            .on_click(cx.listener(|this, _, _, cx| this.turn_automix(cx)))
    }

    /// The word in the Columns toolbar, with the light its other switches have.
    pub(super) fn automix_in_toolbar(&self, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.col_pal();
        let on = self.settings.automix;
        div()
            .id("col-automix")
            .h(px(22.))
            .px(px(if narrow { 5. } else { 8. }))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(5.))
            .rounded(px(3.))
            .border_1()
            .border_color(if on { p.accent } else { p.border })
            .cursor_pointer()
            .text_size(px(11.5))
            .when(on, |b| b.bg(p.select).text_color(p.select_fg))
            .when(!on, |b| b.text_color(p.muted).hover(|b| b.bg(p.raised).text_color(p.fg)))
            .when(!narrow, |b| b.child(div().size(px(7.)).rounded_full().bg(if on { p.accent } else { p.border })))
            .child("Automix")
            .tooltip(move |window, cx| {
                gpui_component::tooltip::Tooltip::new(if on { "Automix is on: songs run into each other" } else { "Automix is off" }).build(window, cx)
            })
            .on_click(cx.listener(|this, _, _, cx| this.turn_automix(cx)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Page, mixes};

    #[test]
    fn lists_are_mixed_and_records_are_not() {
        for page in [Page::Queue, Page::Liked, Page::Library, Page::Playlist(3), Page::Remote("VLPL1".into())] {
            assert!(mixes(&page));
        }
        for page in [Page::Home, Page::Remote("MPREb_1".into()), Page::Remote("UC1".into()), Page::Group { kind: "Album", name: "x".into() }] {
            assert!(!mixes(&page));
        }
    }
}
