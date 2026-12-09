use super::*;
use crate::files::tree::EntryKind;

fn file(name: &str) -> &'static str {
    icon_path(EntryKind::File, false, false, name)
}
fn dir(name: &str, expanded: bool) -> &'static str {
    icon_path(EntryKind::Dir, false, expanded, name)
}

#[test]
fn language_extensions() {
    assert_eq!(file("main.rs"), "icons/rust.svg");
    assert_eq!(file("app.py"), "icons/python.svg");
    assert_eq!(file("index.js"), "icons/javascript.svg");
    assert_eq!(file("index.ts"), "icons/typescript.svg");
    assert_eq!(file("App.tsx"), "icons/react.svg");
    assert_eq!(file("page.html"), "icons/html.svg");
    assert_eq!(file("style.css"), "icons/css.svg");
    assert_eq!(file("data.json"), "icons/json.svg");
    assert_eq!(file("Cargo.toml"), "icons/toml.svg");
    assert_eq!(file("config.yaml"), "icons/yaml.svg");
    assert_eq!(file("README.md"), "icons/markdown.svg");
    assert_eq!(file("build.sh"), "icons/shell.svg");
    assert_eq!(file("main.go"), "icons/go.svg");
    assert_eq!(file("main.zig"), "icons/zig.svg");
    assert_eq!(file("lib.c"), "icons/c.svg");
    assert_eq!(file("app.cpp"), "icons/cpp.svg");
    assert_eq!(file("schema.sql"), "icons/sql.svg");
}

#[test]
fn new_language_extensions() {
    assert_eq!(file("Main.java"), "icons/java.svg");
    assert_eq!(file("app.kt"), "icons/kotlin.svg");
    assert_eq!(file("App.vue"), "icons/vue.svg");
    assert_eq!(file("App.svelte"), "icons/svelte.svg");
    assert_eq!(file("View.swift"), "icons/swift.svg");
    assert_eq!(file("app.rb"), "icons/ruby.svg");
    assert_eq!(file("Program.cs"), "icons/csharp.svg");
    assert_eq!(file("main.scala"), "icons/scala.svg");
    assert_eq!(file("init.lua"), "icons/lua.svg");
    assert_eq!(file("app.dart"), "icons/dart.svg");
    assert_eq!(file("app.ex"), "icons/elixir.svg");
    assert_eq!(file("server.erl"), "icons/erlang.svg");
    assert_eq!(file("main.hs"), "icons/haskell.svg");
    assert_eq!(file("app.nim"), "icons/nim.svg");
    assert_eq!(file("main.jl"), "icons/julia.svg");
    assert_eq!(file("query.gql"), "icons/graphql.svg");
    assert_eq!(file("api.proto"), "icons/proto.svg");
    assert_eq!(file("index.astro"), "icons/astro.svg");
    assert_eq!(file("schema.prisma"), "icons/prisma.svg");
    assert_eq!(file("config.xml"), "icons/xml.svg");
    assert_eq!(file("data.tf"), "icons/terraform.svg");
    assert_eq!(file("config.nix"), "icons/nix.svg");
    assert_eq!(file("script.ps1"), "icons/powershell.svg");
    assert_eq!(file("analysis.r"), "icons/r.svg");
    assert_eq!(file("main.elm"), "icons/elm.svg");
    assert_eq!(file("lib.ml"), "icons/ocaml.svg");
    assert_eq!(file("core.clj"), "icons/clojure.svg");
    assert_eq!(file("notebook.ipynb"), "icons/jupyter.svg");
    assert_eq!(file("data.csv"), "icons/table.svg");
    assert_eq!(file("module.wasm"), "icons/webassembly.svg");
}

#[test]
fn tooling_filenames() {
    assert_eq!(file(".editorconfig"), "icons/editorconfig.svg");
    assert_eq!(file(".eslintrc.json"), "icons/eslint.svg");
    assert_eq!(file(".prettierrc"), "icons/prettier.svg");
    assert_eq!(file("jest.config.ts"), "icons/jest.svg");
    assert_eq!(file("vite.config.ts"), "icons/vite.svg");
    assert_eq!(file("package.json"), "icons/nodejs.svg");
    assert_eq!(file("bun.lock"), "icons/bun.svg");
    assert_eq!(file("go.mod"), "icons/go-mod.svg");
    assert_eq!(file("Makefile"), "icons/makefile.svg");
    assert_eq!(file("docker-compose.yml"), "icons/docker.svg");
    assert_eq!(file("requirements.txt"), "icons/python-misc.svg");
}

#[test]
fn media_and_archives() {
    assert_eq!(file("photo.png"), "icons/image.svg");
    assert_eq!(file("clip.mp4"), "icons/video.svg");
    assert_eq!(file("song.mp3"), "icons/audio.svg");
    assert_eq!(file("dist.zip"), "icons/archive.svg");
    assert_eq!(file("Cargo.lock"), "icons/lock.svg");
}

#[test]
fn special_names() {
    assert_eq!(file("Dockerfile"), "icons/docker.svg");
    assert_eq!(file(".gitignore"), "icons/lock.svg");
    assert_eq!(file(".env"), "icons/lock.svg");
    assert_eq!(file(".env.production"), "icons/lock.svg");
}

#[test]
fn default_fallback() {
    assert_eq!(file("binary"), "icons/file.svg");
    assert_eq!(file("unknown.xyz"), "icons/file.svg");
}

#[test]
fn folder_basic() {
    assert_eq!(dir("myproject", false), "icons/folder.svg");
    assert_eq!(dir("myproject", true), "icons/folder-open.svg");
}

#[test]
fn folder_special() {
    assert_eq!(dir(".git", false), "icons/folder-git.svg");
    assert_eq!(dir(".git", true), "icons/folder-git.svg");
    assert_eq!(dir(".github", false), "icons/folder-github.svg");
    assert_eq!(dir("node_modules", false), "icons/folder-node.svg");
    assert_eq!(dir(".next", false), "icons/folder-next.svg");
    assert_eq!(dir(".nuxt", false), "icons/folder-nuxt.svg");
    assert_eq!(dir(".svelte-kit", false), "icons/folder-svelte.svg");
    assert_eq!(dir("src", false), "icons/folder-src.svg");
    assert_eq!(dir("dist", false), "icons/folder-dist.svg");
    assert_eq!(dir("build", false), "icons/folder-dist.svg");
    assert_eq!(dir("test", false), "icons/folder-test.svg");
    assert_eq!(dir("tests", false), "icons/folder-test.svg");
    assert_eq!(dir("__tests__", false), "icons/folder-test.svg");
    assert_eq!(dir("config", false), "icons/folder-config.svg");
    assert_eq!(dir("docs", false), "icons/folder-docs.svg");
    assert_eq!(dir("lib", false), "icons/folder-lib.svg");
    assert_eq!(dir("api", false), "icons/folder-api.svg");
    assert_eq!(dir("coverage", false), "icons/folder-coverage.svg");
    assert_eq!(dir(".vscode", false), "icons/folder-vscode.svg");
}

#[test]
fn symlink() {
    assert_eq!(
        icon_path(EntryKind::File, true, false, "link"),
        "icons/symlink.svg"
    );
    assert_eq!(
        icon_path(EntryKind::Dir, true, false, "src"),
        "icons/symlink.svg"
    );
}

#[test]
fn pending_and_unloaded_dir() {
    use crate::files::tree::EntryKind;
    assert_eq!(
        icon_path(EntryKind::UnloadedDir, false, false, "somelib"),
        "icons/folder.svg"
    );
    assert_eq!(
        icon_path(EntryKind::PendingDir, false, true, "somelib"),
        "icons/folder-open.svg"
    );
}
