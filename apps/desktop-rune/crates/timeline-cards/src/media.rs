//! Pictures an agent looked at or got back from a tool.

use rune::{El, Tx, row};
use serde_json::{Value, json};
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_store::{DynamicTool, Item};
use t3_timeline_user::{Media, Picture, Source, image, open_media, retry, thumbnail};
use t3_ui::{Icon, text_button};

use crate::line::{self, Line};

const MOST: usize = 8;
const HEIGHT: f32 = 160.0;
const WIDEST: f32 = 420.0;

pub(crate) fn has_images(tool: &DynamicTool) -> bool {
    viewed(tool).is_some() || (!tool.output_omitted && count(tool.output.as_ref()) > 0)
}

fn viewed(tool: &DynamicTool) -> Option<&str> {
    let path = tool.viewed_image_path.as_deref()?.trim();
    let (_, extension) = path.rsplit_once('.')?;
    let known = ["png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "svg"];
    known.iter().any(|known| extension.eq_ignore_ascii_case(known)).then_some(path)
}

/// How many pictures a tool's output holds. The server names them by their place among these.
fn count(output: Option<&Value>) -> usize {
    let Some(output) = output else { return 0 };
    let content = output.get("content").unwrap_or(output);
    let blocks = content.as_array().map_or(std::slice::from_ref(content), Vec::as_slice);
    blocks.iter().filter(|block| is_image(block)).count().min(MOST)
}

fn is_image(block: &Value) -> bool {
    let source = &block["source"];
    let kind = match source["type"].as_str() {
        Some("base64") => source["media_type"].as_str(),
        _ => block["mimeType"].as_str(),
    };
    let known = ["image/png", "image/jpeg", "image/gif", "image/webp"];
    block["type"] == "image" && kind.is_some_and(|kind| known.contains(&kind))
}

pub(crate) fn card(app: &App, thread: &ThreadRef, item: &Item, tool: &DynamicTool) -> El {
    let key = format!("images-{}", item.id);
    let (sources, pictures): (Vec<Source>, Vec<Media>) = match viewed(tool) {
        Some(path) => {
            let source = Source::media_file(thread, path);
            let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
            (vec![source.clone()], vec![Media::image(&key, source, name).path(path)])
        }
        None => (0..count(tool.output.as_ref()))
            .map(|index| {
                let source = output_source(thread, item, index);
                let name = t(app, "Image {number}", &[("number", (index + 1).into())]);
                (source.clone(), Media::image(format!("{key}-{index}"), source, name))
            })
            .unzip(),
    };
    let title = item.title.as_deref().map(str::trim).filter(|title| !title.is_empty());
    let label = title.or(tool.tool_name.as_deref()).map(str::to_owned);
    let label = label.unwrap_or_else(|| t(app, "Image", &[]));
    let shown = sources.iter().enumerate().map(|(index, source)| {
        picture(app, thread, &key, &pictures, index, source, tool.viewed_image_dimensions.as_ref())
    });
    let shown = row().w_full().gap(8.0).py(4.0).flex_wrap().children(shown);
    Line::new(key.clone(), line::mark(app, Icon::Image), line::words(app, label.clone()), label)
        .below(shown)
        .build(app)
}

fn output_source(thread: &ThreadRef, item: &Item, index: usize) -> Source {
    let resource = json!({
        "_tag": "tool-output-image",
        "threadId": item.thread_id,
        "itemId": item.id,
        "index": index,
    });
    Source::resource(&thread.environment, &resource)
}

fn picture(
    app: &App,
    thread: &ThreadRef,
    key: &str,
    all: &[Media],
    index: usize,
    source: &Source,
    told: Option<&Value>,
) -> El {
    // The side the thumbnail asks for, so both share one decode.
    let loaded = image(app, source, Some(WIDEST * 1.5));
    if let Picture::Failed(_) = loaded {
        let source = source.clone();
        let again = text_button(app, format!("{key}-again-{index}"), t(app, "Try again", &[]), {
            move |app: &mut App, tx: &mut Tx| {
                retry(app, &source);
                tx.animated();
            }
        });
        let why = line::words(app, t(app, "Image unavailable", &[]));
        return row().gap(8.0).items_center().child(why).child(again);
    }
    let told = told
        .and_then(|size| Some([size["width"].as_f64()? as f32, size["height"].as_f64()? as f32]));
    let size = fit(loaded.natural_size().or(told));
    let (all, thread) = (all.to_vec(), thread.clone());
    thumbnail(app, &all[index], size, 8.0).on_press(move |app: &mut App, tx: &mut Tx| {
        open_media(app, tx, all.clone(), index, Some(thread.clone()));
    })
}

/// The size a picture is drawn at: never enlarged, and never too thin to press.
fn fit(natural: Option<[f32; 2]>) -> [f32; 2] {
    let Some([w, h]) = natural.filter(|size| size[0] > 0.0 && size[1] > 0.0) else {
        return [HEIGHT * 4.0 / 3.0, HEIGHT];
    };
    let scale = (HEIGHT / h).min(WIDEST / w).min(1.0);
    [(w * scale).max(24.0), (h * scale).max(24.0)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_pictures_are_found_in_every_shape() {
        let claude =
            json!({ "type": "image", "source": { "type": "base64", "media_type": "image/png" } });
        let mcp = json!({ "type": "image", "mimeType": "image/jpeg" });
        let words = json!({ "type": "text", "text": "hi" });
        assert_eq!(count(Some(&json!([words, claude, mcp]))), 2);
        assert_eq!(count(Some(&json!({ "content": [mcp] }))), 1);
        assert_eq!(count(Some(&claude)), 1);
        assert_eq!(count(Some(&json!({ "type": "image", "mimeType": "image/x-odd" }))), 0);
        assert_eq!(count(Some(&json!("image"))), 0);
    }
}
