//! Names of programming and data languages, as code highlighters know them.

use std::path::Path;

/// By the name of the file, or by its extension.
pub fn of(path: &Path) -> Option<&'static str> {
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    let find = |table: &[(&'static str, &str)], wanted: &str| {
        let found = table
            .iter()
            .find(|(_, names)| names.split(' ').any(|name| name == wanted));
        found.map(|(language, _)| *language)
    };
    // `Dockerfile.dev` and `.env.local` are of the same kind as those without an addition.
    find(NAMES, &name)
        .or_else(|| find(EXTENSIONS, name.rsplit_once('.')?.1))
        .or_else(|| {
            let start = name.char_indices().skip(1).find(|(_, c)| *c == '.')?.0;
            find(NAMES, &name[..start])
        })
}

const NAMES: &[(&str, &str)] = &[
    ("docker", "dockerfile containerfile"),
    ("makefile", "makefile gnumakefile"),
    ("cmake", "cmakelists.txt"),
    ("ruby", "gemfile rakefile podfile vagrantfile brewfile"),
    ("groovy", "jenkinsfile"),
    ("python", "sconstruct sconscript wscript"),
    ("go", "go.mod go.sum"),
    (
        "ignore",
        ".gitignore .dockerignore .npmignore .eslintignore .prettierignore .ignore .gitattributes",
    ),
    ("ini", ".editorconfig .gitconfig .npmrc .gitmodules"),
    ("json", ".babelrc .eslintrc .prettierrc composer.lock"),
    ("toml", "cargo.lock poetry.lock"),
    ("yaml", ".clang-format .clang-tidy"),
    (
        "shellscript",
        ".bashrc .bash_profile .profile .zshrc .zprofile .envrc",
    ),
    ("dotenv", ".env"),
    ("apache", ".htaccess"),
];

const EXTENSIONS: &[(&str, &str)] = &[
    ("asm", "asm s nasm"),
    ("autohotkey", "ahk"),
    ("bat", "bat cmd"),
    ("c", "c h"),
    ("clojure", "clj cljs edn"),
    ("cmake", "cmake"),
    ("cpp", "cpp hpp cc cxx hh hxx ino"),
    ("csharp", "cs csx"),
    ("css", "css"),
    ("csv", "csv tsv"),
    ("dart", "dart"),
    ("diff", "diff patch"),
    ("docker", "dockerfile"),
    ("elixir", "ex exs"),
    ("erlang", "erl hrl"),
    ("fsharp", "fs fsx fsi"),
    ("glsl", "glsl vert frag"),
    ("go", "go"),
    ("graphql", "graphql gql"),
    ("groovy", "groovy gradle"),
    ("haskell", "hs"),
    ("hlsl", "hlsl fx"),
    ("html", "html htm xhtml"),
    ("ini", "ini cfg conf inf properties desktop reg"),
    ("java", "java"),
    ("javascript", "js mjs cjs"),
    ("json", "json webmanifest geojson har ipynb"),
    ("jsonc", "jsonc json5 code-workspace"),
    ("jsonl", "jsonl ndjson"),
    ("jsx", "jsx"),
    ("julia", "jl"),
    ("kotlin", "kt kts"),
    ("latex", "tex sty cls bib"),
    ("less", "less"),
    ("log", "log"),
    ("lua", "lua"),
    ("makefile", "mk mak"),
    ("markdown", "md markdown mdown mkd"),
    ("matlab", "m"),
    ("mdx", "mdx"),
    ("nim", "nim"),
    ("nix", "nix"),
    ("objective-cpp", "mm"),
    ("pascal", "pas dpr"),
    ("perl", "pl pm"),
    ("php", "php"),
    ("powershell", "ps1 psm1 psd1"),
    ("prisma", "prisma"),
    ("proto", "proto"),
    ("python", "py pyw pyi"),
    ("r", "r"),
    ("ruby", "rb gemspec"),
    ("rust", "rs"),
    ("sass", "sass"),
    ("scala", "scala sbt"),
    ("scss", "scss"),
    ("shellscript", "sh bash zsh fish"),
    ("solidity", "sol"),
    ("sql", "sql"),
    ("srt", "srt vtt ass"),
    ("svelte", "svelte"),
    ("swift", "swift"),
    ("terraform", "tf tfvars hcl"),
    ("toml", "toml"),
    ("tsx", "tsx"),
    ("typescript", "ts mts cts"),
    ("vb", "vb vbs bas"),
    ("viml", "vim"),
    ("vue", "vue"),
    ("wasm", "wat"),
    ("wgsl", "wgsl"),
    (
        "xml",
        "xml xsd xsl xslt xaml csproj vbproj vcxproj props targets plist config resx rss atom",
    ),
    ("yaml", "yml yaml"),
    ("zig", "zig"),
];

#[cfg(test)]
mod tests {
    use super::of;
    use std::path::Path;

    #[test]
    fn languages_follow_the_name() {
        for (name, language) in [
            ("a/main.rs", Some("rust")),
            ("PACKAGE.JSON", Some("json")),
            ("Dockerfile", Some("docker")),
            ("Dockerfile.dev", Some("docker")),
            ("CMakeLists.txt", Some("cmake")),
            (".gitignore", Some("ignore")),
            (".env.local", Some("dotenv")),
            ("Makefile", Some("makefile")),
            ("readme.md", Some("markdown")),
            ("notes.txt", None),
            ("rs", None),
            ("a.unknown", None),
        ] {
            assert_eq!(of(Path::new(name)), language, "{name}");
        }
    }
}
