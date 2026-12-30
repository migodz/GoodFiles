// What `cargo metadata` and `pnpm licenses` cannot tell: packages published without their
// licence, and code that is not a package of its own, shipped or downloaded later.
//
// `versions` is the range that was checked: "0.39" covers 0.39.x. Any other version fails, so
// that somebody looks again. Paths start at the root of the repository; "<crate>/" stands for
// the folder of the crate named in `crate`.

export interface MissingText {
  name: string;
  versions: string;
  files: string[];
  /** Where the text was taken from. */
  source: string;
}

/** Fonts and libraries in a package that are under the licence of the package itself. */
export interface CoveredContent {
  name: string;
  versions: string;
  reason: string;
}

export interface Component {
  name: string;
  /** Read from a file where possible, so that it cannot fall behind. */
  version: string | { file: string; match: RegExp };
  license: string;
  url: string;
  files: string[];
  /** Listed only when this crate ships, and says where its C code and libraries come from. */
  crate?: string;
  /** Versions of `crate`, or of the component itself when there is none. */
  versions?: string;
  /** Names of its .dll and .exe files in the application folder, see `--application`. */
  binaries?: string[];
  /** Not in the installer: GoodFiles downloads it when the user asks for a feature. */
  onDemand?: true;
}

const texts = "installer/licenses/texts";

export const missingTexts: MissingText[] = [
  {
    name: "alloc-stdlib",
    versions: "0.2",
    files: [`${texts}/alloc-stdlib.txt`],
    source:
      "https://github.com/dropbox/rust-alloc-no-stdlib/blob/ae42d22078b98549e987d2f03d12df7b984fde47/LICENSE",
  },
  {
    name: "ts-rs",
    versions: "12",
    files: [`${texts}/ts-rs.txt`],
    source:
      "https://github.com/Aleph-Alpha/ts-rs/blob/7182ad8289596097235406b715fa04506443b4ad/LICENSE",
  },
  ...["webview2-com", "webview2-com-sys"].map((name) => ({
    name,
    versions: "0.39",
    files: [`${texts}/webview2-com.txt`],
    source:
      "https://github.com/wravery/webview2-rs/blob/edc2caf886175ccaebe86078c9cfe1ae2a187328/LICENSE",
  })),
];

export const coveredContent: CoveredContent[] = ["inter", "noto-sans-sc"].map((name) => ({
  name: `@fontsource-variable/${name}`,
  versions: "6",
  reason: "The package is the font, and its LICENSE is the OFL-1.1 text of the font.",
}));

export const components: Component[] = [
  {
    // Notices of the parts of the library that a Windows program contains. After raising the
    // version, compare library/std/Cargo.toml and COPYRIGHT-library.html of the toolchain.
    name: "Rust Standard Library",
    version: { file: "rust-toolchain.toml", match: /channel = "([\d.]+)"/ },
    versions: "1.99",
    license: "MIT OR Apache-2.0",
    url: "https://github.com/rust-lang/rust",
    files: [`${texts}/rust-library.txt`],
  },
  {
    name: "SQLite",
    version: { file: "<crate>/sqlite3/sqlite3.h", match: /SQLITE_VERSION\s+"([\d.]+)"/ },
    license: "Public domain",
    url: "https://www.sqlite.org/copyright.html",
    files: [`${texts}/sqlite.txt`],
    crate: "libsqlite3-sys",
  },
  {
    // Offered under BSD or GPL-2.0. The BSD licence is the one used.
    name: "Zstandard",
    version: {
      file: "<crate>/Cargo.toml",
      match: /^version = "[\d.]+\+zstd\.([\d.]+)"/m,
    },
    license: "BSD-3-Clause OR GPL-2.0-only",
    url: "https://github.com/facebook/zstd",
    files: ["<crate>/zstd/LICENSE"],
    crate: "zstd-sys",
  },
  {
    // The static library in the crate. Its version is the file version of WebView2Loader.dll
    // beside it; the text is https://www.nuget.org/packages/Microsoft.Web.WebView2/<version>/License
    name: "Microsoft WebView2 Loader",
    version: "1.0.3800.47",
    license: "BSD-3-Clause",
    url: "https://www.nuget.org/packages/Microsoft.Web.WebView2/1.0.3800.47",
    files: [`${texts}/webview2-loader.txt`],
    crate: "webview2-com-sys",
    versions: "0.39.1",
  },
  {
    name: "pinyin-data",
    version: { file: "crates/matcher/data/generate.mjs", match: /pinyin-data\/v([\d.]+)\// },
    license: "MIT AND Unicode-3.0",
    url: "https://github.com/mozillazg/pinyin-data",
    // Its readings come from the Unihan database.
    files: ["crates/matcher/data/LICENSE-pinyin-data", "crates/matcher/data/LICENSE-unihan"],
    crate: "gf-matcher",
  },
  {
    name: "Open Chinese Convert (OpenCC)",
    version: { file: "crates/matcher/data/generate.mjs", match: /OpenCC\/ver\.([\d.]+)\// },
    license: "Apache-2.0",
    url: "https://github.com/BYVoid/OpenCC",
    files: [`${texts}/opencc.txt`],
    crate: "gf-matcher",
  },
  {
    // The local model runs in the official build. The archives for Windows come without this
    // text. Taken from LICENSE at the tag; keep the version equal to the one downloaded.
    name: "llama.cpp",
    version: "b13368",
    license: "MIT",
    url: "https://github.com/ggml-org/llama.cpp/tree/b13368",
    files: [`${texts}/llama-cpp.txt`],
    onDemand: true,
  },
  {
    // libomp.dll in the same archives, which name its licence LICENSE-LLVM-OpenMP. The version is
    // GGML_OPENMP_LLVM_VERSION in ggml/src/CMakeLists.txt at the tag of llama.cpp. Taken from
    // https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/openmp/LICENSE.TXT
    name: "LLVM OpenMP",
    version: "22.1.8",
    license: "Apache-2.0 WITH LLVM-exception",
    url: "https://github.com/llvm/llvm-project/tree/llvmorg-22.1.8/openmp",
    files: [`${texts}/llvm-openmp.txt`],
    onDemand: true,
  },
];
