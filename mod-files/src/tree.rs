use std::collections::HashMap;
use std::collections::hash_map::Entry;

use crate::{FileList, ListRefusal, ModPath, TreeRefusal};

impl FileList {
    /// No two paths, and no path and folder, may become one file on a system that ignores letter case.
    ///
    /// # Errors
    /// `ListRefusal::Tree` naming the first path that breaks a tree rule.
    pub fn check_tree<'p>(paths: impl IntoIterator<Item = &'p ModPath>) -> Result<(), ListRefusal> {
        Self::tree_refusal(paths).map_err(ListRefusal::Tree)
    }

    fn tree_refusal<'p>(paths: impl IntoIterator<Item = &'p ModPath>) -> Result<(), TreeRefusal> {
        let paths: Vec<&ModPath> = paths.into_iter().collect();
        let mut lowered = String::with_capacity(paths.iter().map(|path| path.as_str().len()).sum());
        let mut spans = Vec::with_capacity(paths.len());
        for path in &paths {
            let start = lowered.len();
            lowered.extend(path.as_str().chars().map(|c| c.to_ascii_lowercase()));
            spans.push(start..lowered.len());
        }
        let spans: Vec<&str> = spans
            .into_iter()
            .map(|span| lowered.get(span).unwrap_or(""))
            .collect();

        let mut seen: HashMap<&str, &ModPath> = HashMap::with_capacity(paths.len());
        let mut folders: HashMap<&str, &ModPath> = HashMap::new();
        for (path, lower) in paths.iter().zip(&spans) {
            match seen.entry(lower) {
                Entry::Occupied(earlier) => {
                    return Err(TreeRefusal::EqualsPath {
                        path: path.to_string(),
                        other: earlier.get().to_string(),
                    });
                }
                Entry::Vacant(place) => {
                    place.insert(path);
                }
            }
            let mut rest = *lower;
            while let Some((folder, _)) = rest.rsplit_once('/') {
                folders.entry(folder).or_insert(path);
                rest = folder;
            }
        }

        for (path, lower) in paths.iter().zip(&spans) {
            if let Some(holder) = folders.get(lower) {
                let folder = holder.as_str().get(..lower.len()).unwrap_or(lower);
                return Err(TreeRefusal::EqualsFolder {
                    path: path.to_string(),
                    folder: format!("{folder}/"),
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ContentHash, ListedFile};

    fn files(paths: &[&str]) -> Vec<ListedFile> {
        paths
            .iter()
            .map(|text| match ModPath::parse(text) {
                Ok(path) => ListedFile {
                    path,
                    size: 0,
                    hash: ContentHash::of(b""),
                },
                Err(refusal) => panic!("{refusal}"),
            })
            .collect()
    }

    #[test]
    fn distinct_paths_and_folders_form_a_tree() {
        let listed = files(&["a/b", "a/c", "ab", "b/a/c", "mod.toml"]);
        assert_eq!(
            FileList::tree_refusal(listed.iter().map(|file| &file.path)),
            Ok(())
        );
    }

    #[test]
    fn two_paths_equal_but_for_letter_case_are_refused() {
        let listed = files(&["Model.glb", "model.glb"]);
        assert_eq!(
            FileList::tree_refusal(listed.iter().map(|file| &file.path)),
            Err(TreeRefusal::EqualsPath {
                path: "model.glb".to_string(),
                other: "Model.glb".to_string()
            })
        );
    }

    #[test]
    fn a_file_where_a_folder_is_is_refused() {
        let listed = files(&["A/b", "a"]);
        assert_eq!(
            FileList::tree_refusal(listed.iter().map(|file| &file.path)),
            Err(TreeRefusal::EqualsFolder {
                path: "a".to_string(),
                folder: "A/".to_string()
            })
        );
        let deeper = files(&["x/Y/z.glb", "x/y"]);
        assert_eq!(
            FileList::tree_refusal(deeper.iter().map(|file| &file.path))
                .map_err(|refusal| refusal.to_string()),
            Err("x/y: equals the folder x/Y/ when letter case is ignored".to_string())
        );
    }
}
