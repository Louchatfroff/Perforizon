use std::collections::HashSet;

use crate::atlas_sources::texture_resource;
use crate::resource_source::ResourceSource;



const SPRITES: [&str; 20] = [
    "gui/sprites/widget/button",
    "gui/sprites/widget/button_highlighted",
    "gui/sprites/widget/button_disabled",
    "gui/sprites/widget/slider",
    "gui/sprites/widget/slider_highlighted",
    "gui/sprites/widget/slider_handle",
    "gui/sprites/widget/slider_handle_highlighted",
    "gui/sprites/widget/tab",
    "gui/sprites/widget/tab_highlighted",
    "gui/sprites/widget/tab_selected",
    "gui/sprites/widget/tab_selected_highlighted",
    "gui/sprites/widget/text_field",
    "gui/sprites/widget/text_field_highlighted",
    "gui/menu_list_background",
    "gui/inworld_menu_list_background",
    "gui/sprites/toast/advancement",
    "gui/sprites/toast/now_playing",
    "gui/sprites/toast/recipe",
    "gui/sprites/toast/system",
    "gui/sprites/toast/tutorial",
];



pub(super) fn among(
    root: &ResourceSource,
    below: Option<&ResourceSource>,
) -> HashSet<&'static str> {
    let Some(below) = below else {
        return HashSet::new();
    };
    SPRITES
        .into_iter()
        .filter(|sprite| {
            let file = texture_resource(sprite, "textures");
            match (root.read(&file), below.read(&file)) {
                (Ok(ours), Ok(theirs)) => ours != theirs,
                (Ok(_), Err(_)) => true,
                _ => false,
            }
        })
        .collect()
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pack_restyles_only_what_it_changes() {
        let folder = |button: &[u8]| {
            let dir = tempfile::tempdir().unwrap();
            let widget = dir.path().join("assets/minecraft/textures/gui/sprites/widget");
            std::fs::create_dir_all(&widget).unwrap();
            std::fs::write(widget.join("button.png"), button).unwrap();
            std::fs::write(widget.join("tab.png"), b"same").unwrap();
            dir
        };
        let (pack, game) = (folder(b"pack"), folder(b"game"));
        let pack = ResourceSource::directory(pack.path().into());
        let below = ResourceSource::directory(game.path().into());
        assert_eq!(
            among(&pack, Some(&below)),
            HashSet::from(["gui/sprites/widget/button"])
        );
        assert!(among(&pack, None).is_empty());
    }
}
