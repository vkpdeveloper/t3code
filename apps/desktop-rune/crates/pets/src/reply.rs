//! The one part of the pet that takes the keyboard: a small window over the chat's reply field,
//! there only while the person writes. Closing it gives the keyboard back.

use rune::{
    AppHandle, Cx, DisplayTarget, El, Key, KeyPolicy, OverlayHandle, OverlayInput, OverlayLevel,
    OverlayOptions, OverlayPlacement, OverlaySpec, TextEdit, Tx, el,
};
use rune_kit::Kit;
use t3_core::App;
use t3_core::theme::Colors;

use crate::overlay::Pet;

const INPUT: &str = "input";

pub struct Field {
    /// On the display, in points.
    pub rect: [f32; 4],
    pub display: DisplayTarget,
    pub draft: TextEdit,
    pub placeholder: String,
    pub kit: Kit,
    pub colors: Colors,
}

pub struct Reply {
    field: Field,
    pet: OverlayHandle<Pet>,
    /// It is only left once it had the keyboard.
    focused: bool,
}

pub fn open(app: &AppHandle<App>, pet: OverlayHandle<Pet>, field: Field) -> OverlayHandle<Reply> {
    let window = app.overlay(move || {
        let [x, y, width, height] = field.rect;
        let options = OverlayOptions {
            placement: Some(OverlayPlacement::Rect { x, y, width, height }),
            display: field.display.clone(),
            level: OverlayLevel::AboveOverlays,
            keys: KeyPolicy::OnDemand,
            input: OverlayInput::All,
            ..OverlayOptions::default()
        };
        let spec = OverlaySpec::new("desktop-pet-reply", (width, height), view)
            .options(options)
            .on_focus(|reply, focused, tx| {
                if focused {
                    tx.focus_when_shown(INPUT, true);
                }
                if reply.focused && !focused {
                    reply.finish(false);
                }
                reply.focused = focused;
            });
        (spec, Reply { field, pet, focused: false })
    });
    window.show();
    window.request_keys();
    window
}

impl Reply {
    /// Hands the words back to the pet, which closes this window.
    fn finish(&mut self, send: bool) {
        let draft = self.field.draft.clone();
        self.pet.update(move |pet, tx| {
            pet.turn(tx, |mind, _| {
                // Already closed, with its words handed over or thrown away.
                if !std::mem::take(&mut mind.typing) {
                    return;
                }
                mind.draft = draft;
                if send {
                    mind.send();
                }
            });
        });
    }
}

fn view(reply: &Reply, _: &mut Cx<Reply>) -> El {
    let Field { draft, placeholder, kit, colors, rect, .. } = &reply.field;
    let input = rune_kit::TextInput::new(draft)
        .label(placeholder.clone())
        .placeholder(placeholder.clone())
        .width(None)
        .height(rect[3])
        .text_style(t3_ui::font::SMALL)
        .on_edit(|reply: &mut Reply| &mut reply.field.draft)
        .on_submit(|reply: &mut Reply, _: &mut Tx| reply.finish(true))
        .on_key_preview(|reply: &mut Reply, key, _| {
            let leaves = key.key == Key::Escape;
            if leaves {
                reply.finish(false);
            }
            leaves
        })
        .build(kit)
        .key(INPUT);
    el().w_full().h_full().radius(8.0).fill(colors.overlay).child(input)
}
