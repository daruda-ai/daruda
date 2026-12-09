use super::*;

fn lane_with(files: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    let flows = flows_dir(dir.path());
    std::fs::create_dir_all(&flows).expect("create flows dir");
    for name in files {
        std::fs::write(flows.join(name), "version: 1\n").expect("write flow");
    }
    dir
}

/// A directory of flow files that is not a lane — the person's own.
fn global_with(files: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    for name in files {
        std::fs::write(dir.path().join(name), "version: 1\n").expect("write flow");
    }
    dir
}

/// The three sources as a lane actually holds them. `project: None` is
/// the ordinary case of a lane whose project has authored nothing.
fn sources(lane: &Path, project: Option<&Path>, global: &Path) -> FlowSources {
    FlowSources {
        lane: lane.to_path_buf(),
        project: project.map(|p| p.to_path_buf()),
        global: global.to_path_buf(),
    }
}

fn names(found: &[FoundFlow]) -> Vec<String> {
    found
        .iter()
        .map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

/// The picker lists what is on disk, sorted, which a `const` array
/// cannot. Anything that is not a flow file stays out of the list.
#[test]
fn only_flow_files_are_listed_and_they_are_sorted() {
    let lane = lane_with(&["b.yaml", "a.yaml", "notes.md", "c.yml"]);
    let global = tempfile::tempdir().expect("tempdir");
    assert_eq!(
        names(&sources(lane.path(), None, global.path()).list_flows()),
        vec!["a.yaml", "b.yaml", "c.yml"]
    );
}

/// A lane that never authored a flow is ordinary, so the picker opens
/// empty rather than reporting a missing directory.
#[test]
fn a_lane_without_a_flows_directory_lists_nothing() {
    let lane = tempfile::tempdir().expect("tempdir");
    let global = tempfile::tempdir().expect("tempdir");
    assert!(
        sources(lane.path(), None, global.path())
            .list_flows()
            .is_empty()
    );
}

/// Both places at once, in one alphabetical list. A fallback would
/// hide every global flow the moment the repo authored its first.
#[test]
fn a_lane_with_its_own_flows_still_reaches_the_global_ones() {
    let lane = lane_with(&["b.yaml"]);
    let global = global_with(&["a.yaml", "c.yaml"]);

    let found = sources(lane.path(), None, global.path()).list_flows();
    assert_eq!(names(&found), vec!["a.yaml", "b.yaml", "c.yaml"]);
    assert_eq!(
        found.iter().map(|f| f.origin).collect::<Vec<_>>(),
        vec![FlowOrigin::Global, FlowOrigin::Repo, FlowOrigin::Global]
    );
}

/// One name, one entry — the repository's. A flow committed with the
/// code has to be the one that runs against that code, and listing
/// both would leave which one ran up to which row was clicked.
#[test]
fn the_repository_s_own_shadows_a_global_flow_of_the_same_name() {
    let lane = lane_with(&["ship.yaml"]);
    let global = global_with(&["ship.yaml", "ship.yml"]);

    let found = sources(lane.path(), None, global.path()).list_flows();
    assert_eq!(names(&found), vec!["ship.yaml", "ship.yml"]);
    assert_eq!(found[0].origin, FlowOrigin::Repo);
    assert!(found[0].path.starts_with(lane.path()));
    // `.yml` is a different file name, so it is not shadowed.
    assert_eq!(found[1].origin, FlowOrigin::Global);
}

/// Only flow files are the person's, same as the repository's.
#[test]
fn a_note_in_the_global_directory_is_not_a_flow() {
    let lane = tempfile::tempdir().expect("tempdir");
    let global = global_with(&["a.yaml", "notes.md"]);
    assert_eq!(
        names(&sources(lane.path(), None, global.path()).list_flows()),
        ["a.yaml"]
    );
}

/// Three places can hold the same name, and the closest to the repository
/// wins — the same precedence the config layers use. Getting this backwards
/// means running a flow the person did not mean, silently.
#[test]
fn the_narrowest_scope_wins_a_name() {
    let lane = tempfile::tempdir().expect("tempdir");
    let project = tempfile::tempdir().expect("tempdir");
    let global = tempfile::tempdir().expect("tempdir");
    let repo_flows = flows_dir(lane.path());
    std::fs::create_dir_all(&repo_flows).expect("mkdir");
    for dir in [
        &repo_flows,
        &project.path().to_path_buf(),
        &global.path().to_path_buf(),
    ] {
        std::fs::write(dir.join("shared.yaml"), "x").expect("write");
    }
    std::fs::write(project.path().join("only-project.yaml"), "x").expect("write");
    std::fs::write(global.path().join("only-global.yaml"), "x").expect("write");

    let found = sources(lane.path(), Some(project.path()), global.path()).list_flows();
    assert_eq!(
        names(&found),
        ["only-global.yaml", "only-project.yaml", "shared.yaml"]
    );
    let shared = found
        .iter()
        .find(|f| f.path.ends_with("shared.yaml"))
        .expect("the shared name is listed once");
    assert_eq!(
        shared.origin,
        FlowOrigin::Repo,
        "the repo's copy is the one offered"
    );

    // Without the repo copy, the project's beats the global one.
    std::fs::remove_file(repo_flows.join("shared.yaml")).expect("rm");
    let found = sources(lane.path(), Some(project.path()), global.path()).list_flows();
    let shared = found
        .iter()
        .find(|f| f.path.ends_with("shared.yaml"))
        .expect("still listed");
    assert_eq!(shared.origin, FlowOrigin::Project);
}

/// A lane whose project has no directory contributes nothing — the list
/// is two entries, not three with a placeholder. A stand-in path would be
/// read for flows and handed to the watcher as if it named somewhere.
/// The lane root arrives resolved, so no caller applies `flows_dir` again.
#[test]
fn a_lane_without_a_project_offers_two_directories() {
    let lane = Path::new("/w");
    let global = Path::new("/g");
    assert_eq!(
        sources(lane, None, global).dirs(),
        vec![
            (flows_dir(lane), FlowOrigin::Repo),
            (global.to_path_buf(), FlowOrigin::Global),
        ]
    );
    assert_eq!(
        sources(lane, Some(Path::new("/p")), global).dirs(),
        vec![
            (flows_dir(lane), FlowOrigin::Repo),
            (PathBuf::from("/p"), FlowOrigin::Project),
            (global.to_path_buf(), FlowOrigin::Global),
        ]
    );
}

/// What a person types becomes a file name, or says why it cannot.
#[test]
fn a_typed_name_becomes_a_flow_file_name() {
    assert_eq!(flow_file_name("ship").as_deref(), Ok("ship.yaml"));
    assert_eq!(flow_file_name("  ship  ").as_deref(), Ok("ship.yaml"));
    assert_eq!(flow_file_name("ship.yaml").as_deref(), Ok("ship.yaml"));
    assert_eq!(flow_file_name(""), Err(FlowNameError::Empty));
    assert_eq!(flow_file_name("   "), Err(FlowNameError::Empty));
    assert_eq!(flow_file_name(".yaml"), Err(FlowNameError::Empty));
    // A separator would write outside the flows directory.
    assert_eq!(flow_file_name("../ship"), Err(FlowNameError::HasSeparator));
    assert_eq!(
        flow_file_name("nested/ship"),
        Err(FlowNameError::HasSeparator)
    );
    assert_eq!(flow_file_name("ship.YAML").as_deref(), Ok("ship.YAML"));
    assert_eq!(flow_file_name("ship.yml").as_deref(), Ok("ship.yml"));
    assert_eq!(flow_file_name(".YML"), Err(FlowNameError::Empty));
}

/// The file travels with the checkout, so a name Windows cannot hold is
/// refused on every host. On NTFS `fix: login.yaml` is a stream on `fix`
/// and never lists; `C:ship.yaml` lands outside the flows folder.
#[test]
fn a_name_windows_cannot_hold_is_refused_everywhere() {
    for name in ["fix: login", "C:ship", "a|b", "con"] {
        assert_eq!(
            flow_file_name(name),
            Err(FlowNameError::Unportable),
            "{name}"
        );
    }
}

#[test]
fn a_flow_extension_is_recognised_in_any_case() {
    assert!(has_flow_extension(Path::new("ship.YAML")));
    assert!(has_flow_extension(Path::new("ship.Yml")));
    assert!(!has_flow_extension(Path::new("ship.json")));
}

/// A name already on disk in that directory is refused rather than
/// silently overwriting someone's flow.
#[test]
fn a_name_already_in_the_directory_is_refused() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("ship.yaml"), "x").expect("write");
    assert_eq!(
        flow_file_name_in(dir.path(), "ship"),
        Err(FlowNameError::Taken)
    );
    assert_eq!(
        flow_file_name_in(dir.path(), "other"),
        Ok(dir.path().join("other.yaml"))
    );
}

/// The trap the origin column exists for: two directories holding
/// `deploy.yaml`, and a dialog that says only the name.
#[test]
fn the_delete_dialog_says_which_of_the_same_name_goes() {
    let project = delete_confirm_body("deploy.yaml", FlowOrigin::Project);
    let global = delete_confirm_body("deploy.yaml", FlowOrigin::Global);
    assert_ne!(project, global);
    assert!(
        project.contains(&origin_label(FlowOrigin::Project)),
        "{project}"
    );
    assert!(
        global.contains(&origin_label(FlowOrigin::Global)),
        "{global}"
    );
}

/// The repository's copy is not the dangerous one — git has it — so it is
/// told apart for what it does say: the deletion reaches the working tree.
#[test]
fn the_repository_copy_gets_its_own_sentence() {
    let repo = delete_confirm_body("deploy.yaml", FlowOrigin::Repo);
    assert!(repo.contains("deploy.yaml"), "{repo}");
    // Against the shared sentence carrying the word `repo`, not against
    // another origin's: an origin word alone makes those differ, so a test
    // comparing them would pass with the repository arm gone.
    assert_ne!(
        repo,
        s::flow::delete_confirm_body("deploy.yaml", origin_label(FlowOrigin::Repo)),
        "the repository's copy fell back to the shared sentence"
    );
}

/// The leaf goes, its parents stay. The lock root mirrors whole tree
/// paths, so `…/flow-locks/Users/me/` is shared with every other lane
/// under it — taking it would strip locks off runs still going.
#[test]
fn forgetting_a_lane_takes_its_own_directory_and_no_ancestor() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = root.path().join("Users/me");
    let mine = shared.join("repo-feat");
    let sibling = shared.join("repo-main");
    for dir in [&mine, &sibling] {
        std::fs::create_dir_all(dir).expect("mkdir");
        std::fs::write(dir.join(".lock"), "pid: 1\n").expect("lock");
    }

    forget_lane_lock(Some(mine.clone()));

    assert!(!mine.exists(), "the removed lane kept its directory");
    assert!(sibling.join(".lock").is_file(), "a sibling lost its lock");
    assert!(shared.is_dir(), "the shared ancestor went with it");

    // Already gone is the ordinary case — two removals race, or the
    // directory was never made because the lane never ran a flow.
    forget_lane_lock(Some(mine));
    forget_lane_lock(None);
}
