//! Extension-to-icon-path mapping for the Files dock.
//!
//! `icon_path` returns an asset path key understood by `DarudaAssets::load`.
//! Callers pass the returned string directly to `gpui::svg().path(...)` (monochrome)
//! or `gpui::img(...)` (color).

use crate::files::tree::EntryKind;
use crate::path_ext::PathExt;

/// Return the asset path for the icon best representing a file-tree entry.
///
/// Directory icons are chosen first by special folder name (e.g. `node_modules`,
/// `.github`), then by expanded state (`folder-open` / `folder`).
/// Symlinks always get `"icons/symlink.svg"`.
/// Files are matched first by exact name (e.g. `Dockerfile`), then by
/// lower-cased extension. Unknown extensions fall back to `"icons/file.svg"`.
pub fn icon_path(kind: EntryKind, is_symlink: bool, is_expanded: bool, name: &str) -> &'static str {
    if is_symlink {
        return "icons/symlink.svg";
    }
    if kind.is_dir() {
        return dir_icon(name, is_expanded);
    }
    file_icon_path(name)
}

fn dir_icon(name: &str, is_expanded: bool) -> &'static str {
    let special = match name {
        // VCS
        ".git" => Some("icons/folder-git.svg"),
        ".github" | ".github/workflows" => Some("icons/folder-github.svg"),
        ".vscode" => Some("icons/folder-vscode.svg"),
        // JS/TS ecosystem
        "node_modules" => Some("icons/folder-node.svg"),
        ".next" => Some("icons/folder-next.svg"),
        ".nuxt" => Some("icons/folder-nuxt.svg"),
        ".svelte-kit" => Some("icons/folder-svelte.svg"),
        // Common project folders
        "src" => Some("icons/folder-src.svg"),
        "dist" | "build" | "bin" | "out" => Some("icons/folder-dist.svg"),
        "test" | "tests" | "__tests__" | "spec" | "specs" => Some("icons/folder-test.svg"),
        "config" | ".config" => Some("icons/folder-config.svg"),
        "docs" | "doc" | "documentation" => Some("icons/folder-docs.svg"),
        "lib" | "vendor" | "third_party" => Some("icons/folder-lib.svg"),
        "api" => Some("icons/folder-api.svg"),
        "coverage" | ".coverage" => Some("icons/folder-coverage.svg"),
        _ => None,
    };
    if let Some(path) = special {
        return path;
    }
    if is_expanded {
        "icons/folder-open.svg"
    } else {
        "icons/folder.svg"
    }
}

fn file_icon_path(name: &str) -> &'static str {
    // Exact filename matches
    match name {
        "Dockerfile" | "Containerfile" => return "icons/docker.svg",
        "docker-compose.yml"
        | "docker-compose.yaml"
        | "docker-compose.override.yml"
        | "docker-compose.override.yaml" => return "icons/docker.svg",
        ".dockerignore" => return "icons/docker.svg",
        ".gitignore" | ".gitattributes" | ".gitmodules" => return "icons/lock.svg",
        ".editorconfig" => return "icons/editorconfig.svg",
        ".eslintrc" | ".eslintrc.js" | ".eslintrc.cjs" | ".eslintrc.json" | ".eslintrc.yml"
        | ".eslintrc.yaml" | ".eslintignore" => return "icons/eslint.svg",
        "eslint.config.js" | "eslint.config.mjs" | "eslint.config.cjs" => return "icons/eslint.svg",
        ".prettierrc" | ".prettierrc.js" | ".prettierrc.cjs" | ".prettierrc.json"
        | ".prettierrc.yml" | ".prettierrc.yaml" | ".prettierignore" => return "icons/prettier.svg",
        "prettier.config.js" | "prettier.config.mjs" | "prettier.config.cjs" => {
            return "icons/prettier.svg";
        }
        "jest.config.js" | "jest.config.ts" | "jest.config.mjs" | "jest.config.cjs"
        | "jest.config.json" => return "icons/jest.svg",
        "vite.config.js" | "vite.config.ts" | "vite.config.mjs" | "vite.config.cjs" => {
            return "icons/vite.svg";
        }
        "webpack.config.js" | "webpack.config.ts" | "webpack.config.mjs" => return "icons/vite.svg",
        "package.json" | "package-lock.json" | ".nvmrc" | ".node-version" => {
            return "icons/nodejs.svg";
        }
        "bun.lock" | "bun.lockb" => return "icons/bun.svg",
        "go.mod" | "go.sum" => return "icons/go-mod.svg",
        "Makefile" | "makefile" | "GNUmakefile" => return "icons/makefile.svg",
        "Rakefile" => return "icons/ruby.svg",
        "Gemfile" | "Gemfile.lock" => return "icons/ruby.svg",
        "Podfile" | "Podfile.lock" => return "icons/swift.svg",
        "pom.xml" => return "icons/java.svg",
        "requirements.txt" | "requirements-dev.txt" | "requirements-test.txt" => {
            return "icons/python-misc.svg";
        }
        "pyproject.toml" => return "icons/python-misc.svg",
        "poetry.lock" => return "icons/poetry.svg",
        "nginx.conf" => return "icons/nginx.svg",
        ".env" | ".env.local" | ".env.development" | ".env.production" | ".env.test" => {
            return "icons/lock.svg";
        }
        _ => {}
    }

    // Extension-based matches
    let ext = std::path::Path::new(name).extension_lower();
    match ext.as_deref() {
        // Rust
        Some("rs") => "icons/rust.svg",
        // Python
        Some("py" | "pyi" | "pyx") => "icons/python.svg",
        // JavaScript
        Some("js" | "mjs" | "cjs") => "icons/javascript.svg",
        // TypeScript
        Some("ts" | "mts" | "cts") => "icons/typescript.svg",
        // JSX/TSX (React)
        Some("jsx" | "tsx") => "icons/react.svg",
        // Web
        Some("html" | "htm") => "icons/html.svg",
        Some("css") => "icons/css.svg",
        Some("scss" | "sass" | "less") => "icons/css.svg",
        // Data/config
        Some("json" | "jsonc" | "json5") => "icons/json.svg",
        Some("toml") => "icons/toml.svg",
        Some("ini" | "cfg" | "conf") => "icons/toml.svg",
        Some("yaml" | "yml") => "icons/yaml.svg",
        // Docs
        Some("md" | "mdx" | "markdown") => "icons/markdown.svg",
        Some("xml" | "xsd" | "xsl" | "xslt" | "plist" | "iml" | "resx") => "icons/xml.svg",
        // Shell
        Some("sh" | "zsh" | "bash" | "fish" | "nu") => "icons/shell.svg",
        Some("ps1" | "psm1" | "psd1" | "ps1xml" | "pssc") => "icons/powershell.svg",
        // Systems / compiled
        Some("go") => "icons/go.svg",
        Some("zig") => "icons/zig.svg",
        Some("c" | "h") => "icons/c.svg",
        Some("cpp" | "cc" | "cxx" | "hpp" | "hxx") => "icons/cpp.svg",
        Some("cs") => "icons/csharp.svg",
        Some("fs" | "fsi" | "fsx" | "fsproj") => "icons/fsharp.svg",
        Some("java" | "jsp") => "icons/java.svg",
        Some("kt" | "kts") => "icons/kotlin.svg",
        Some("scala" | "sc") => "icons/scala.svg",
        Some("swift") => "icons/swift.svg",
        Some("dart") => "icons/dart.svg",
        Some("rb" | "rbs" | "erb") => "icons/ruby.svg",
        Some("lua") => "icons/lua.svg",
        Some("ex" | "exs" | "heex" | "leex" | "eex") => "icons/elixir.svg",
        Some("erl" | "hrl") => "icons/erlang.svg",
        Some("hs" | "lhs") => "icons/haskell.svg",
        Some("nim" | "nimble") => "icons/nim.svg",
        Some("jl") => "icons/julia.svg",
        Some("r" | "rmd") => "icons/r.svg",
        Some("elm") => "icons/elm.svg",
        Some("ml" | "mli" | "cmx") => "icons/ocaml.svg",
        Some("clj" | "cljc" | "cljs" | "edn") => "icons/clojure.svg",
        // Web frameworks
        Some("vue") => "icons/vue.svg",
        Some("svelte") => "icons/svelte.svg",
        Some("astro") => "icons/astro.svg",
        // API / schema
        Some("gql" | "graphql") => "icons/graphql.svg",
        Some("proto") => "icons/proto.svg",
        // Infra
        Some("tf" | "tfvars" | "tfstate") => "icons/terraform.svg",
        Some("nix") => "icons/nix.svg",
        // Data
        Some("sql") => "icons/sql.svg",
        Some("csv" | "tsv" | "tab") => "icons/table.svg",
        Some("ipynb") => "icons/jupyter.svg",
        Some("wasm") => "icons/webassembly.svg",
        // Tooling
        Some("prisma") => "icons/prisma.svg",
        // Lock / security
        Some("lock") => "icons/lock.svg",
        Some("pem" | "key" | "crt" | "cer" | "p12" | "pfx") => "icons/lock.svg",
        // Media
        Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "ico" | "bmp" | "tiff" | "avif" | "svg") => {
            "icons/image.svg"
        }
        Some("mp4" | "mov" | "mkv" | "avi" | "webm" | "flv" | "m4v") => "icons/video.svg",
        Some("mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "opus") => "icons/audio.svg",
        // Archives
        Some("zip" | "tar" | "gz" | "bz2" | "xz" | "7z" | "rar" | "zst") => "icons/archive.svg",
        _ => "icons/file.svg",
    }
}

#[cfg(test)]
mod tests;
