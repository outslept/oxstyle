use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct ReferenceRoots {
    sources: Vec<String>,
    files: Vec<PathBuf>,
}

impl ReferenceRoots {
    pub(crate) fn new(sources: Vec<String>, files: Vec<PathBuf>) -> Self {
        Self {
            sources,
            files: files.into_iter().map(|file| normalize(&file)).collect(),
        }
    }

    pub fn sources(&self) -> impl Iterator<Item = &str> {
        self.sources.iter().map(String::as_str)
    }

    pub(crate) fn source_slices(&self) -> &[String] {
        &self.sources
    }

    pub(crate) fn contains_file(&self, path: &Path) -> bool {
        let normalized = normalize(path);
        self.files.iter().any(|file| *file == normalized)
    }
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !matches!(
                    out.components().next_back(),
                    Some(Component::RootDir | Component::Prefix(_))
                ) {
                    out.push(Component::ParentDir);
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}
