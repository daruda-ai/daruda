//! How the app answers the engine's "where is the flow this one includes":
//! from the same three scopes, with the same precedence, as the picker.

use super::flow_paths::FlowSources;
use daruda_flow::{FlowError, IncludeSource, IncludedFlow, Inspected, LoadedFlow};

impl IncludeSource for FlowSources {
    fn find(&self, flow: &str) -> std::io::Result<Option<IncludedFlow>> {
        let Some((path, _)) = self.locate(flow) else {
            return Ok(None);
        };
        included(&path, std::fs::read(&path)?).map(Some)
    }
}

/// The flow at `path` from the bytes read there. Text that is not UTF-8 is
/// refused as unreadable, the way a run reads its own flow file, rather than
/// patched with replacement characters into a flow nobody wrote.
fn included(path: &std::path::Path, bytes: Vec<u8>) -> std::io::Result<IncludedFlow> {
    let text = String::from_utf8(bytes)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    Ok(IncludedFlow {
        text,
        dir: path
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_default(),
    })
}

/// One lookup an expansion made: the name, and the file it found then with a
/// SHA-256 of its bytes — `None` when nothing answered to it or its bytes
/// could not be read. Either way the flow does not load, and a start that
/// finds bytes there later no longer matches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::workspace) struct IncludeSeen {
    name: String,
    file: Option<(std::path::PathBuf, [u8; 32])>,
}

/// [`FlowSources`] that remember every lookup, so a reader can later tell
/// whether the same expansion would read the same bytes: an included flow
/// edited, shadowed by a narrower scope, or newly there all differ.
pub(in crate::workspace) struct RecordingSources<'a> {
    sources: &'a FlowSources,
    seen: std::cell::RefCell<Vec<IncludeSeen>>,
}

impl<'a> RecordingSources<'a> {
    pub(in crate::workspace) fn new(sources: &'a FlowSources) -> Self {
        Self {
            sources,
            seen: Default::default(),
        }
    }

    pub(in crate::workspace) fn into_seen(self) -> Vec<IncludeSeen> {
        self.seen.into_inner()
    }
}

impl IncludeSource for RecordingSources<'_> {
    fn find(&self, flow: &str) -> std::io::Result<Option<IncludedFlow>> {
        use sha2::{Digest as _, Sha256};
        let found = self
            .sources
            .locate(flow)
            .map(|(path, _)| (std::fs::read(&path), path));
        self.seen.borrow_mut().push(IncludeSeen {
            name: flow.to_string(),
            file: found.as_ref().and_then(|(bytes, path)| {
                let bytes = bytes.as_ref().ok()?;
                Some((path.clone(), Sha256::digest(bytes).into()))
            }),
        });
        let Some((bytes, path)) = found else {
            return Ok(None);
        };
        included(&path, bytes?).map(Some)
    }
}

/// `daruda_flow::load`, expanding includes from `sources` when there are
/// any to look in. Without them an include is refused, which is the
/// engine's answer for a flow read where no flows can be found.
pub(in crate::workspace) fn load_flow(
    text: &str,
    profile: Option<&str>,
    sources: Option<&FlowSources>,
) -> Result<LoadedFlow, FlowError> {
    match sources {
        Some(sources) => daruda_flow::load_with(text, profile, sources),
        None => daruda_flow::load(text, profile),
    }
}

/// [`load_flow`]'s `inspect`.
pub(in crate::workspace) fn inspect_flow(
    text: &str,
    profile: Option<&str>,
    sources: Option<&FlowSources>,
) -> Result<Inspected, FlowError> {
    match sources {
        Some(sources) => daruda_flow::inspect_with(text, profile, sources),
        None => daruda_flow::inspect(text, profile),
    }
}

#[cfg(test)]
mod tests;
