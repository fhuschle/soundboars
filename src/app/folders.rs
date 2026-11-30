//! Subfolders on the board: a tab's tiles are grouped by the subfolder their file is in. The tab
//! folder's own clips come first (without a header), then every subfolder depth-first under a
//! header that opens and closes it ([`TabConfig::expanded`](crate::config::TabConfig::expanded);
//! closed by default). A closed folder hides its clips and its subfolders. Only folders with
//! sounds somewhere below them are shown. Search results are grouped the same way but always
//! open.

use std::collections::BTreeMap;

use crate::library::folder_sort_key;

use super::AppState;
use super::clips::ClipId;

/// A run of tiles on the board, under a folder header unless they're directly in the tab folder.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub header: Option<Header>,
    /// Empty while the folder is closed.
    pub clips: Vec<ClipId>,
}

/// The header of a subfolder's tiles.
#[derive(Debug, Clone, PartialEq)]
pub struct Header {
    pub tab: usize,
    /// Relative to the tab folder, with `/` separators.
    pub folder: String,
    /// What the header shows: the folder's name, or its whole relative path in search results.
    pub name: String,
    /// How many folders it's nested in below the tab folder.
    pub depth: usize,
    pub expanded: bool,
    /// `false` in search results, which are always open.
    pub collapsible: bool,
}

impl AppState {
    /// What the board shows: the search results while searching, else the selected tab's tiles
    /// (in its saved order), grouped by subfolder.
    pub fn board(&self) -> Vec<Group> {
        if self.is_searching() {
            return self.search_groups();
        }
        self.tab_groups()
    }

    /// Opens or closes a subfolder of a tab on the board; returns whether the tab exists.
    pub fn toggle_folder(&mut self, tab: usize, folder: &str) -> bool {
        let Some(config) = self.config.tabs.get_mut(tab) else {
            return false;
        };
        if !config.expanded.remove(folder) {
            config.expanded.insert(folder.to_owned());
        }
        true
    }

    /// The tab and subfolder of the clip's file.
    fn folder_of(&self, clip: &ClipId) -> Option<(usize, &str)> {
        let (tab, sound) = self.library.find(&clip.path)?;
        Some((tab, sound.folder.as_str()))
    }

    fn tab_groups(&self) -> Vec<Group> {
        let tab = self.tab;
        // Keyed by the sort key first, so the map iterates depth-first.
        let mut folders: BTreeMap<(Vec<String>, String), Vec<ClipId>> = BTreeMap::new();
        for clip in self.tab_clips() {
            let folder = self.folder_of(&clip).map_or("", |(_, folder)| folder);
            for ancestor in ancestors(folder) {
                let key = (folder_sort_key(ancestor), ancestor.to_owned());
                folders.entry(key).or_default();
            }
            let key = (folder_sort_key(folder), folder.to_owned());
            folders.entry(key).or_default().push(clip);
        }
        let expanded = |folder: &str| {
            (self.config.tabs.get(tab)).is_some_and(|config| config.expanded.contains(folder))
        };
        let mut groups = Vec::new();
        for ((parts, folder), clips) in folders {
            if folder.is_empty() {
                if !clips.is_empty() {
                    groups.push(Group {
                        header: None,
                        clips,
                    });
                }
                continue;
            }
            if !ancestors(&folder).all(expanded) {
                continue;
            }
            let open = expanded(&folder);
            groups.push(Group {
                header: Some(Header {
                    tab,
                    name: folder.rsplit('/').next().unwrap_or_default().to_owned(),
                    depth: parts.len() - 1,
                    folder,
                    expanded: open,
                    collapsible: true,
                }),
                clips: if open { clips } else { Vec::new() },
            });
        }
        groups
    }

    /// The search results in runs of the same tab and subfolder; subfolders get a header with
    /// their whole path.
    fn search_groups(&self) -> Vec<Group> {
        let mut groups: Vec<Group> = Vec::new();
        let mut current = None;
        for clip in self.search_results() {
            let (tab, folder) = self.folder_of(&clip).unwrap_or((0, ""));
            let here = Some((tab, folder.to_owned()));
            if current != here || groups.is_empty() {
                current = here;
                let header = (!folder.is_empty()).then(|| Header {
                    tab,
                    folder: folder.to_owned(),
                    name: folder.to_owned(),
                    depth: 0,
                    expanded: true,
                    collapsible: false,
                });
                groups.push(Group {
                    header,
                    clips: Vec::new(),
                });
            }
            if let Some(group) = groups.last_mut() {
                group.clips.push(clip);
            }
        }
        groups
    }
}

/// The folders `folder` is nested in, outermost first, without the tab folder (`""`) and without
/// `folder` itself: `"a/b/c"` → `"a"`, `"a/b"`.
fn ancestors(folder: &str) -> impl Iterator<Item = &str> {
    (folder.match_indices('/')).map(move |(index, _)| &folder[..index])
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::app::clips::file_stem;
    use crate::config::{ClipKey, Config, TabConfig};

    struct Fixture {
        _dir: tempfile::TempDir,
        state: AppState,
    }

    /// One tab: `Root.wav`, `Memes/Bruh.wav`, `Memes/Old/Horn.wav`, `sfx/Clap.wav`.
    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().expect("temp dir");
        for file in [
            "Root.wav",
            "Memes/Bruh.wav",
            "Memes/Old/Horn.wav",
            "sfx/Clap.wav",
        ] {
            let path = dir.path().join(file);
            fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            fs::write(path, b"").expect("write");
        }
        let config = Config {
            tabs: vec![TabConfig::for_folder(dir.path().to_owned())],
            ..Config::default()
        };
        Fixture {
            state: AppState::new(config),
            _dir: dir,
        }
    }

    /// Each group as `[<folder> <open>/<closed>] tiles…`.
    fn layout(state: &AppState) -> Vec<String> {
        (state.board().iter())
            .map(|group| {
                let mut parts = Vec::new();
                if let Some(header) = &group.header {
                    let mark = if header.expanded { "open" } else { "closed" };
                    let indent = "  ".repeat(header.depth);
                    parts.push(format!("{indent}[{} {mark}]", header.name));
                }
                parts.extend(group.clips.iter().map(|clip| file_stem(&clip.path)));
                parts.join(" ")
            })
            .collect()
    }

    #[test]
    fn subfolders_start_closed_and_hide_what_is_below_them() {
        let f = fixture();
        assert_eq!(layout(&f.state), ["Root", "[Memes closed]", "[sfx closed]"]);
        assert_eq!(f.state.visible_clips().len(), 1, "only the shown tiles");
    }

    #[test]
    fn opening_folders_shows_their_tiles_and_subfolders() {
        let mut f = fixture();
        assert!(f.state.toggle_folder(0, "Memes"));
        assert_eq!(
            layout(&f.state),
            [
                "Root",
                "[Memes open] Bruh",
                "  [Old closed]",
                "[sfx closed]"
            ]
        );
        f.state.toggle_folder(0, "Memes/Old");
        assert_eq!(layout(&f.state)[2], "  [Old open] Horn");

        f.state.toggle_folder(0, "Memes");
        assert_eq!(
            layout(&f.state),
            ["Root", "[Memes closed]", "[sfx closed]"],
            "closing a folder hides its open subfolders"
        );
        assert!(
            f.state.config.tabs[0].expanded.contains("Memes/Old"),
            "but remembers them"
        );
        assert!(!f.state.toggle_folder(5, "Memes"), "no such tab");
    }

    #[test]
    fn folders_without_sounds_directly_inside_still_show_their_subfolders() {
        let f = fixture();
        fs::remove_file(f._dir.path().join("Memes/Bruh.wav")).expect("remove");
        let mut state = AppState::new(f.state.config.clone());
        state.toggle_folder(0, "Memes");
        assert_eq!(
            layout(&state),
            ["Root", "[Memes open]", "  [Old closed]", "[sfx closed]"]
        );
    }

    #[test]
    fn search_results_show_closed_folders_with_their_path() {
        let mut f = fixture();
        f.state.search = "o".to_owned();
        assert_eq!(layout(&f.state), ["Root", "[Memes/Old open] Horn"]);
        let header = f.state.board()[1].header.clone().expect("header");
        assert!(!header.collapsible);
        f.state.search = "nothing".to_owned();
        assert!(f.state.board().is_empty());
    }

    #[test]
    fn tiles_keep_the_saved_order_within_their_folder() {
        let mut f = fixture();
        let dir = f._dir.path().to_owned();
        fs::write(dir.join("Memes/Airhorn.wav"), b"").expect("write");
        f.state.library.changed(&dir.join("Memes/Airhorn.wav"));
        f.state.toggle_folder(0, "Memes");
        f.state.config.tabs[0].order = ["Memes/Bruh.wav", "Root.wav"].map(ClipKey::from).to_vec();
        assert_eq!(layout(&f.state)[1], "[Memes open] Bruh Airhorn");

        let [bruh, airhorn] = [1, 2].map(|index| f.state.visible_clips()[index].clone());
        let root = f.state.visible_clips()[0].clone();
        assert!(!f.state.move_clip(&root, &airhorn, true), "other folder");
        assert!(f.state.move_clip(&bruh, &airhorn, true));
        assert_eq!(layout(&f.state)[1], "[Memes open] Airhorn Bruh");
    }

    #[test]
    fn ancestors_are_the_enclosing_folders() {
        assert_eq!(ancestors("a/b/c").collect::<Vec<_>>(), ["a", "a/b"]);
        assert_eq!(ancestors("a").count(), 0);
        assert_eq!(ancestors("").count(), 0);
    }
}
