//! What the local model consists of and where it comes from: one model and the program that
//! runs it. Another version of either is another folder, so files never mix.

/// A file that never changes: its checksum decides whether a download is good.
#[derive(Debug, Clone, Copy)]
pub struct RemoteFile {
    pub name: &'static str,
    pub bytes: u64,
    /// SHA-256 in lower case.
    pub sha256: &'static str,
    /// Where the file is, see [`Mirror`]. A file can be in one place only.
    pub addresses: &'static [&'static str],
}

/// Position in `RemoteFile::addresses`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Mirror {
    HuggingFace,
    /// Fast in mainland China, where the other one cannot be reached.
    ModelScope,
}

#[derive(Debug, Clone, Copy)]
pub struct Catalog {
    pub folder: &'static str,
    /// The language model, then the part that lets it see pictures.
    pub files: [RemoteFile; 2],
    pub program: Program,
}

#[derive(Debug, Clone, Copy)]
pub struct Program {
    pub folder: &'static str,
    /// A zip file with everything in its root.
    pub archive: RemoteFile,
    /// All that is taken out of the archive, and all that may be in the folder.
    pub files: &'static [ProgramFile],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProgramFile {
    pub name: &'static str,
    pub bytes: u64,
    /// SHA-256 in lower case.
    pub sha256: &'static str,
}

impl Catalog {
    pub fn download_bytes(&self) -> u64 {
        self.model_bytes() + self.program.archive.bytes
    }

    pub fn installed_bytes(&self) -> u64 {
        let program = self.program.files.iter().map(|file| file.bytes);
        self.model_bytes() + program.sum::<u64>()
    }

    fn model_bytes(&self) -> u64 {
        self.files.iter().map(|file| file.bytes).sum()
    }
}

pub const NAME: &str = "Qwen3.5 4B";

/// Qwen3.5-4B by Alibaba Cloud, Apache-2.0, as converted by the authors of llama.cpp.
///
/// ModelScope is asked for `master`: its documentation describes no address for a revision.
/// Should the file there change, the checksum rejects it and the other mirror is used.
pub const QWEN: Catalog = Catalog {
    folder: "qwen3.5-4b-8d43d974",
    files: [
        RemoteFile {
            name: "Qwen3.5-4B-Q4_K_M.gguf",
            bytes: 3_032_091_584,
            sha256: "217002fa8008ef4fc6d548353a3aebef055a96e6ff8e0e2c0953ef8254a89c14",
            addresses: &[
                "https://huggingface.co/ggml-org/Qwen3.5-4B-GGUF/resolve/8d43d974efc48399cb58957ad49c8b26bf5a109c/Qwen3.5-4B-Q4_K_M.gguf",
                "https://modelscope.cn/models/ggml-org/Qwen3.5-4B-GGUF/resolve/master/Qwen3.5-4B-Q4_K_M.gguf",
            ],
        },
        RemoteFile {
            name: "mmproj-Qwen3.5-4B-Q8_0.gguf",
            bytes: 366_894_560,
            sha256: "5a5ba634d46f9888599963bfc52194eadf099e1efdbee46d71957d911cf62654",
            addresses: &[
                "https://huggingface.co/ggml-org/Qwen3.5-4B-GGUF/resolve/8d43d974efc48399cb58957ad49c8b26bf5a109c/mmproj-Qwen3.5-4B-Q8_0.gguf",
                "https://modelscope.cn/models/ggml-org/Qwen3.5-4B-GGUF/resolve/master/mmproj-Qwen3.5-4B-Q8_0.gguf",
            ],
        },
    ],
    program: LLAMA,
};

/// The server of llama.cpp 1.2.0 with its libraries, without its other programs.
#[cfg(not(target_arch = "aarch64"))]
const LLAMA: Program = Program {
    folder: "llama-b13368-x64",
    archive: RemoteFile {
        name: "llama-b13368-bin-win-vulkan-x64.zip",
        bytes: 30_696_248,
        sha256: "77549767d85ad0fa04d8c5823394baad7b24ee032e2f444b065c65d51e125a07",
        addresses: &[
            "https://github.com/ggml-org/llama.cpp/releases/download/b13368/llama-b13368-bin-win-vulkan-x64.zip",
        ],
    },
    files: LLAMA_FILES,
};

/// One `ggml-cpu` library for each generation of processors; the program picks one.
#[cfg(not(target_arch = "aarch64"))]
#[rustfmt::skip]
const LLAMA_FILES: &[ProgramFile] = &[
    ProgramFile { name: "LICENSE-LLVM-OpenMP", bytes: 19_741, sha256: "fdad1758a9e1f9d5a81e18879b3406772115edc92c24bfa36b70c654f325e8e4" },
    ProgramFile { name: "ggml-base.dll", bytes: 889_344, sha256: "71ece3f497486a5cd3c08893039b0ae44a8eae3833c157b7ef55e475ba3892c1" },
    ProgramFile { name: "ggml-cpu-alderlake.dll", bytes: 1_544_192, sha256: "3bcf7f7d7f01101e189cbb5758fc33ac9e0f3241d6f9134c1ee792b47077cf90" },
    ProgramFile { name: "ggml-cpu-cannonlake.dll", bytes: 1_781_760, sha256: "f9fb5c4033e0655cf11586cba2d3d0100592260e96fcb7351b20ac14fa837537" },
    ProgramFile { name: "ggml-cpu-cascadelake.dll", bytes: 1_751_552, sha256: "cbf18d2dd1f2a394c1351ae9ecaeb2b0ccf62592c7120d94b697acd9104b5c64" },
    ProgramFile { name: "ggml-cpu-cooperlake.dll", bytes: 1_760_256, sha256: "f8e5d7440010aa6ebe6d0d0fcee4e3c0b53d6c395ce1c6c25227fff769a893fd" },
    ProgramFile { name: "ggml-cpu-haswell.dll", bytes: 1_551_872, sha256: "f172cffa8600ade4d46d8c0ea403c5f3159b48d589202cfb058a6befd2355c77" },
    ProgramFile { name: "ggml-cpu-icelake.dll", bytes: 1_760_256, sha256: "cdad66b5ed5ad8ad16e63f5a77eda192029dac2b1e9808e0810aba174531aadb" },
    ProgramFile { name: "ggml-cpu-ivybridge.dll", bytes: 1_418_240, sha256: "2192762a2ddf644c67635d2916422be1488a19d84e6de20bc9b142e59d3aeb90" },
    ProgramFile { name: "ggml-cpu-piledriver.dll", bytes: 1_413_120, sha256: "10c72c810179201b4a6f801a37593f724580f833cde7be6c827bd50df1edb479" },
    ProgramFile { name: "ggml-cpu-sandybridge.dll", bytes: 1_390_080, sha256: "7fd77da17d81509ede9978177f95d8590e3157bb9d2fb00ae7f71b38a3614ec0" },
    ProgramFile { name: "ggml-cpu-sapphirerapids.dll", bytes: 2_038_784, sha256: "0c736ece3cd7d1c9b53d41a0caa2d8beee5d6ab927582585e3439f1a5caa6c3c" },
    ProgramFile { name: "ggml-cpu-skylakex.dll", bytes: 1_773_056, sha256: "d71160cdb034b017c238b352cbbbbe6750d7a9358245183e608ff55df2c843e5" },
    ProgramFile { name: "ggml-cpu-sse42.dll", bytes: 1_012_736, sha256: "4b80a936290ef3a493569c122ae7b0751cb56fd721640c9d70592a9f83a771d8" },
    ProgramFile { name: "ggml-cpu-x64.dll", bytes: 1_000_448, sha256: "d23cd00a3fe8eed14f99b91a73187f2d1e900d0ddfb8673780159d14e223d416" },
    ProgramFile { name: "ggml-cpu-zen4.dll", bytes: 1_769_472, sha256: "e72f464e72aa0f2ceb876bbc33efab741e7de67a62c02fb94160cac5653f5eaf" },
    ProgramFile { name: "ggml-vulkan.dll", bytes: 7_783_936, sha256: "9eed4cc83f20c1d04f8085b8a2fb0aa6f33ab3eec24de43b8a4f1efbacbdc3fd" },
    ProgramFile { name: "ggml.dll", bytes: 78_848, sha256: "7e929a23a5c800668d81862aad853286cf23c828651bf8adfef38567c85fd3d7" },
    ProgramFile { name: "libomp.dll", bytes: 856_064, sha256: "1e4222f195d84e7355109d778e751dfe3c085e42c947f7fe3d7853181329dd40" },
    ProgramFile { name: "llama-common.dll", bytes: 8_876_032, sha256: "953a9c36db72f4edc162a728ef9cb9b02da7d85bbb0d1b0eaeb031a552361ebb" },
    ProgramFile { name: "llama-server-impl.dll", bytes: 10_365_440, sha256: "31923b72b5b436294df62dc2804ece4bbffc30228166bc0cad6b9e3f63b6703c" },
    ProgramFile { name: "llama-server.exe", bytes: 10_240, sha256: "489ac235aecb3e3778bc2d42dec27d9eb06079cffbd9471a3d20dc97dd68fae2" },
    ProgramFile { name: "llama.dll", bytes: 4_456_960, sha256: "626c7a7d36af55e49eafafa7027006d3acce3514330be559d9c49376d7251d8e" },
    ProgramFile { name: "mtmd.dll", bytes: 3_492_352, sha256: "987ae9aba8773228d4c0043a60f0ffff833693fc9e2c0fd6268f4f2058119ca2" },
];

/// The server of llama.cpp 1.2.0 with its libraries, without its other programs.
#[cfg(target_arch = "aarch64")]
const LLAMA: Program = Program {
    folder: "llama-b13368-arm64",
    archive: RemoteFile {
        name: "llama-b13368-bin-win-vulkan-arm64.zip",
        bytes: 18_888_251,
        sha256: "2ec662c8493b390b331fd7ac5162a7841f8c41555422f30767326817c0947400",
        addresses: &[
            "https://github.com/ggml-org/llama.cpp/releases/download/b13368/llama-b13368-bin-win-vulkan-arm64.zip",
        ],
    },
    files: LLAMA_FILES,
};

#[cfg(target_arch = "aarch64")]
#[rustfmt::skip]
const LLAMA_FILES: &[ProgramFile] = &[
    ProgramFile { name: "LICENSE-LLVM-OpenMP", bytes: 19_741, sha256: "fdad1758a9e1f9d5a81e18879b3406772115edc92c24bfa36b70c654f325e8e4" },
    ProgramFile { name: "ggml-base.dll", bytes: 740_352, sha256: "395185bebb1b39c030d64feeacf1c3ffcf3b394b1a9adea697dd724acd2c6624" },
    ProgramFile { name: "ggml-cpu.dll", bytes: 925_184, sha256: "33f31cff3c821c2a261adf0aad1e0e9352e614ef11774e31db3bb9a670f60a13" },
    ProgramFile { name: "ggml-vulkan.dll", bytes: 10_772_992, sha256: "ce52b07079f91f44c40ea1de733d83117ed3d42e0ce84f956f9e5b599c11eb06" },
    ProgramFile { name: "ggml.dll", bytes: 70_144, sha256: "baa8a339b563819b8a3e3563636d038f859079cf3543617bebd3eeab1435050d" },
    ProgramFile { name: "libomp.dll", bytes: 786_432, sha256: "190b39fe8c05d985b1dce3fd01f35ce1327954562c4e128b1d107e5033f83d61" },
    ProgramFile { name: "llama-common.dll", bytes: 7_796_736, sha256: "fad8ca0331654233a722b8affd0cc44dbf0793c0e193533ffc8327d4524b3b63" },
    ProgramFile { name: "llama-server-impl.dll", bytes: 9_341_952, sha256: "8615edb18334221862db209060faa7ea5946138504e664b2ee577e892a09e860" },
    ProgramFile { name: "llama-server.exe", bytes: 10_752, sha256: "4ad8099030486311f7c84bcfb7b92b249d9854f406c2a45388d4a66c9372e47f" },
    ProgramFile { name: "llama.dll", bytes: 3_872_256, sha256: "b5c9f7710d131ef168ea8d695388bb9897dd058ac0914da127eea8cf4c5088f2" },
    ProgramFile { name: "mtmd.dll", bytes: 2_976_256, sha256: "baa25964b88cbc8a53629e282e4a55cbc88a749de1e2fcecd1646b39ac343538" },
];
