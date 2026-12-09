//! The one call a host makes: text in, an executable flow out, or every
//! problem that stopped it.
//!
//! Stages run in order and the first failing one reports — a flow that
//! cannot merge has no `Flow` to build a graph from, and one with a cycle
//! has no order to check outputs against. `resolve` and `validate` collect
//! every issue in their stage; `FlowGraph::build` stops at the first
//! `DuplicateId` or `UnknownDep`.

use crate::error::{FlowError, ValidationIssue, ValidationKind};
use crate::graph::{FlowGraph, GraphError};
use crate::model::Flow;
use crate::{parse, resolve, validate};

/// A flow and the graph built from it.
///
/// One value because the two are only meaningful together: every graph
/// question is asked about a node of *that* flow, and asking it of another
/// flow's graph returns an empty answer rather than an error — a check
/// that silently passes. Held privately so the pair can only come from
/// [`load`], which is the only thing that builds them in step.
#[derive(Debug)]
pub struct LoadedFlow {
    name: Option<String>,
    flow: Flow,
    graph: FlowGraph,
    includes: Vec<crate::include::IncludeSite>,
}

impl LoadedFlow {
    /// The optional title carried into the resolved run specification.
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    pub fn flow(&self) -> &Flow {
        &self.flow
    }

    pub fn graph(&self) -> &FlowGraph {
        &self.graph
    }

    /// The `include` nodes this flow was expanded from, in file order. Empty
    /// for a flow with none, and for a run's `run.yaml`, which holds the
    /// expansion and not the includes.
    pub fn includes(&self) -> &[crate::include::IncludeSite] {
        &self.includes
    }
}

/// The profiles this flow declares, in the order a host should offer
/// them. Parsing only — the choice has to be made before anything can be
/// merged, so this cannot come out of [`load`].
pub fn profiles(text: &str) -> Result<Vec<String>, FlowError> {
    Ok(parse::parse_flow_file(text)?.profiles.into_keys().collect())
}

/// A flow that resolved and whose graph built, beside whatever the
/// graph-dependent rules refused about it.
///
/// Both halves are real, and that is the whole point: `validate::validate`
/// runs *on* a resolved flow and a built graph, so every issue it reports is
/// about a flow that can be drawn. An editor can show the picture and the
/// problem together, where [`load`] has to choose one.
///
/// The earlier stages have no such pair to offer — a file that does not parse,
/// resolve, or build a graph leaves nothing to draw — so they stay `Err`.
pub struct Inspected {
    pub loaded: LoadedFlow,
    /// Empty when the flow is runnable. Non-empty means [`load`] refuses it.
    pub issues: Vec<ValidationIssue>,
}

/// Parse, merge under `profile`, build the graph, and run the
/// graph-dependent rules — reporting the last stage's verdict rather than
/// acting on it.
///
/// An `include` node is refused here (`IncludeUnavailable`): nothing tells
/// this call where flows are. [`inspect_with`] is the same with a source.
pub fn inspect(text: &str, profile: Option<&str>) -> Result<Inspected, FlowError> {
    inspect_in(
        text,
        profile,
        None,
        &crate::include::IncludeChain::default(),
    )
}

/// [`inspect`], expanding each `include` from the flows `includes` finds.
pub fn inspect_with(
    text: &str,
    profile: Option<&str>,
    includes: &dyn crate::include::IncludeSource,
) -> Result<Inspected, FlowError> {
    inspect_in(
        text,
        profile,
        Some(includes),
        &crate::include::IncludeChain::default(),
    )
}

/// [`load`], expanding each `include` from the flows `includes` finds.
pub fn load_with(
    text: &str,
    profile: Option<&str>,
    includes: &dyn crate::include::IncludeSource,
) -> Result<LoadedFlow, FlowError> {
    refuse_issues(inspect_with(text, profile, includes)?)
}

/// The one body of every inspection. `chain` is the includes already being
/// expanded above this flow, so a flow including itself is refused.
pub(crate) fn inspect_in(
    text: &str,
    profile: Option<&str>,
    includes: Option<&dyn crate::include::IncludeSource>,
    chain: &crate::include::IncludeChain,
) -> Result<Inspected, FlowError> {
    let file = parse::parse_flow_file(text)?;
    // After the shape parses and before anything is merged: these are the
    // keys serde could not police itself (see `parse::schema_issues`), and
    // a node whose `deps` was mistyped must not reach the graph builder.
    let issues = parse::schema_issues(text);
    if !issues.is_empty() {
        return Err(FlowError::Validate(issues));
    }
    let name = file.name.clone();
    let (flow, includes) = match includes {
        Some(source) => crate::include::expand(file, profile, source, chain),
        None => resolve::resolve(file, profile).map(|flow| (flow, Vec::new())),
    }
    .map_err(FlowError::Validate)?;
    let graph = FlowGraph::build(&flow).map_err(|e| FlowError::Validate(vec![graph_issue(e)]))?;
    let issues = validate::validate(&flow, &graph);
    Ok(Inspected {
        loaded: LoadedFlow {
            name,
            flow,
            graph,
            includes,
        },
        issues,
    })
}

/// The same, for everyone who needs a flow that will actually run.
///
/// Every path to an agent session goes through here, so the rules stay a
/// refusal no matter what the editor is willing to draw.
pub fn load(text: &str, profile: Option<&str>) -> Result<LoadedFlow, FlowError> {
    refuse_issues(inspect(text, profile)?)
}

fn refuse_issues(inspected: Inspected) -> Result<LoadedFlow, FlowError> {
    if inspected.issues.is_empty() {
        Ok(inspected.loaded)
    } else {
        Err(FlowError::Validate(inspected.issues))
    }
}

/// A graph failure is a validation result to the host, which knows only
/// `FlowError`. `GraphError` stays a distinct type inside the crate so the
/// graph module can be tested without the error taxonomy.
fn graph_issue(error: GraphError) -> ValidationIssue {
    let message = error.to_string();
    match error {
        GraphError::DuplicateId(id) => ValidationIssue {
            node: Some(id),
            kind: ValidationKind::DuplicateId,
            message,
        },
        GraphError::UnknownDep { node, dep } => ValidationIssue {
            node: Some(node),
            kind: ValidationKind::UnknownDep { dep },
            message,
        },
        GraphError::Cycle(_) => ValidationIssue {
            node: None,
            kind: ValidationKind::Cycle,
            message,
        },
    }
}

#[cfg(test)]
mod tests;
