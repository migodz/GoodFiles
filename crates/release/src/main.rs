//! Packs and signs a version, and puts it into the installer. See installer/README.md.

mod pack;

use gf_install::{
    ARCHITECTURE, Bundle, Installation, LAUNCHER, PublicKey, Release, Source, hex, write_bundle,
};
use std::error;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::ControlFlow;
use std::path::Path;
use std::process::ExitCode;

type Error = Box<dyn error::Error + Send + Sync>;

const USAGE: &str = "\
usage:
  goodfiles-release pack --version <version> --folder <application> --out <folder> [--notes <address>]
  goodfiles-release sign --manifest <file> --out <release>
  goodfiles-release verify --release <release> --package <file> --key <public key>
  goodfiles-release bundle --setup <program> --release <release> --package <file> --key <public key> --out <installer>
  goodfiles-release keygen

`sign` reads the private key from the environment variable GOODFILES_SIGNING_KEY.";

/// An argument would be visible to every program on the computer, and in logs.
const SIGNING_KEY: &str = "GOODFILES_SIGNING_KEY";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}", without_keys(&error.to_string()));
            ExitCode::FAILURE
        }
    }
}

/// Errors and results name the files, and somebody may have passed a key as one of them.
fn without_keys(text: &str) -> String {
    // More than the hash of a commit has, and still most of a key that was not copied whole.
    const LENGTH: usize = 41;
    text.split_inclusive(|c: char| !c.is_ascii_hexdigit())
        .map(|part| {
            let end = part.trim_end_matches(|c: char| !c.is_ascii_hexdigit());
            match end.len() {
                LENGTH.. => format!("<hidden>{}", &part[end.len()..]),
                _ => part.to_owned(),
            }
        })
        .collect()
}

fn run(args: &[String]) -> Result<(), Error> {
    let (command, options) = args.split_first().ok_or(USAGE)?;
    match command.as_str() {
        "pack" => {
            let [version, folder, out, notes] =
                values(options, ["--version", "--folder", "--out", "--notes"])?;
            pack(needed(version)?, needed(folder)?, needed(out)?, notes)
        }
        "sign" => {
            let [manifest, out] = values(options, ["--manifest", "--out"])?;
            sign(needed(manifest)?, needed(out)?)
        }
        "verify" => {
            let [release, package, key] = values(options, ["--release", "--package", "--key"])?;
            verify(needed(release)?, needed(package)?, needed(key)?)
        }
        "bundle" => {
            let [setup, release, package, key, out] = values(
                options,
                ["--setup", "--release", "--package", "--key", "--out"],
            )?;
            bundle(
                needed(setup)?,
                needed(release)?,
                needed(package)?,
                needed(key)?,
                needed(out)?,
            )
        }
        "keygen" => {
            values(options, [])?;
            keygen()
        }
        _ => Err(USAGE.into()),
    }
}

/// The values of these options. The usage does not repeat what was given, which could be a key
/// in the wrong place.
fn values<'a, const N: usize>(
    args: &'a [String],
    names: [&str; N],
) -> Result<[Option<&'a str>; N], Error> {
    let mut values = [None; N];
    let (pairs, rest) = args.as_chunks::<2>();
    for [name, value] in pairs {
        let place = names
            .iter()
            .zip(&mut values)
            .find_map(|(known, place)| (known == name && place.is_none()).then_some(place));
        *place.ok_or(USAGE)? = Some(value.as_str());
    }
    if rest.is_empty() {
        Ok(values)
    } else {
        Err(USAGE.into())
    }
}

fn needed(value: Option<&str>) -> Result<&str, Error> {
    value.ok_or_else(|| USAGE.into())
}

fn read(path: &str) -> Result<Vec<u8>, Error> {
    fs::read(path).map_err(|error| format!("{path}: {error}").into())
}

fn write(path: impl AsRef<Path>, content: &[u8]) -> Result<(), Error> {
    let path = path.as_ref();
    fs::write(path, content).map_err(|error| format!("{}: {error}", path.display()))?;
    let line = format!("{}: {} bytes", path.display(), content.len());
    println!("{}", without_keys(&line));
    Ok(())
}

fn pack(version: &str, folder: &str, out: &str, notes: Option<&str>) -> Result<(), Error> {
    let version = semver::Version::parse(version).map_err(|error| format!("--version: {error}"))?;
    let (folder, out) = (Path::new(folder), Path::new(out));
    if is_inside(out, folder)? {
        return Err("--out is inside of --folder: the next package would contain this one".into());
    }
    let name = format!("GoodFiles-{version}-{ARCHITECTURE}");
    let package = pack::pack(folder, version, notes.map(str::to_owned))?;
    let mut manifest = serde_json::to_vec_pretty(&package.manifest)?;
    manifest.push(b'\n');
    fs::create_dir_all(out)?;
    write(out.join(format!("{name}.pkg")), &package.content)?;
    write(out.join(format!("{name}.json")), &manifest)
}

/// Also when `path` does not exist yet.
fn is_inside(path: &Path, folder: &Path) -> Result<bool, Error> {
    let folder = folder
        .canonicalize()
        .map_err(|error| pack::at(folder, error))?;
    let path = std::path::absolute(path)?;
    let existing = path.ancestors().find_map(|path| path.canonicalize().ok());
    Ok(existing.is_some_and(|path| path.starts_with(folder)))
}

fn sign(manifest: &str, out: &str) -> Result<(), Error> {
    let key = std::env::var(SIGNING_KEY)
        .ok()
        .and_then(|key| hex::decode(key.trim()))
        .ok_or_else(|| format!("{SIGNING_KEY} is not set to a private key"))?;
    let manifest = String::from_utf8(read(manifest)?)?;
    write(out, &Release::sign(&manifest, &key)?)?;
    println!("public key: {}", PublicKey::of(&key));
    Ok(())
}

fn verify(release: &str, package: &str, key: &str) -> Result<(), Error> {
    let release = Release::open(&read(release)?, &[key.parse()?])?;
    let package = open(package)?;
    let length = package.metadata()?.len();
    install(&release, &mut Package(package), length)
}

/// Installs the package into a temporary folder, exactly as every computer will.
fn install(release: &Release, package: &mut dyn Source, length: u64) -> Result<(), Error> {
    let manifest = release.manifest();
    let packed: u64 = manifest.files.iter().map(|file| file.packed).sum();
    if length != packed {
        return Err("the package has another length than the release says".into());
    }
    let folder = std::env::temp_dir().join(format!("goodfiles-release-{}", std::process::id()));
    fs::create_dir(&folder)?;
    let prepared =
        Installation::at(&folder).prepare(release, package, &mut |_| ControlFlow::Continue(()));
    let removed = fs::remove_dir_all(&folder);
    let name = prepared?;
    removed?;
    let size: u64 = manifest.files.iter().map(|file| file.size).sum();
    println!(
        "{name}: {} files, {size} bytes, {packed} packed",
        manifest.files.len()
    );
    Ok(())
}

/// Puts the release and its package behind the setup program. Whatever would make the installer
/// fail on every computer fails here, and then `out` stays as it was.
fn bundle(setup: &str, release: &str, package: &str, key: &str, out: &str) -> Result<(), Error> {
    if let Ok(existing) = fs::canonicalize(out) {
        for input in [setup, release, package] {
            if fs::canonicalize(input).is_ok_and(|input| input == existing) {
                return Err(format!("--out would replace {input}").into());
            }
        }
    }
    let program = read(setup)?;
    let trusted: PublicKey = key.parse()?;
    if !contains(&program, trusted.to_string().as_bytes()) {
        return Err(format!("{setup} was not built with this key in GOODFILES_PUBLIC_KEY").into());
    }
    let envelope = read(release)?;
    let files = Release::open(&envelope, &[trusted])?
        .manifest()
        .files
        .clone();
    if !files.iter().any(|file| file.path == LAUNCHER) {
        return Err(format!("the release has no {LAUNCHER}").into());
    }
    let unfinished = format!("{out}.{}.new", std::process::id());
    let written = write_installer(&program, &envelope, package, &trusted, &unfinished)
        .and_then(|()| Ok(fs::rename(&unfinished, out)?));
    if let Err(error) = written {
        let _ = fs::remove_file(&unfinished);
        return Err(format!("{out}: {error}").into());
    }
    let line = format!("{out}: {} bytes", fs::metadata(out)?.len());
    println!("{}", without_keys(&line));
    Ok(())
}

/// Writes it, reads it again and installs it once.
fn write_installer(
    program: &[u8],
    envelope: &[u8],
    package: &str,
    trusted: &PublicKey,
    to: &str,
) -> Result<(), Error> {
    let mut package = open(package)?;
    write_bundle(program, envelope, &mut package, &mut File::create_new(to)?)?;
    let mut bundle = Bundle::open(Path::new(to))?.ok_or("the installer is not complete")?;
    let release = Release::open(&bundle.release()?, &[*trusted])?;
    let length = bundle.package_size();
    install(&release, &mut bundle, length)
}

fn contains(program: &[u8], text: &[u8]) -> bool {
    program.windows(text.len()).any(|part| part == text)
}

fn open(path: &str) -> Result<File, Error> {
    File::open(path).map_err(|error| format!("{path}: {error}").into())
}

struct Package(File);

impl Source for Package {
    fn read(&mut self, offset: u64, _: u64) -> io::Result<Box<dyn Read + '_>> {
        self.0.seek(SeekFrom::Start(offset))?;
        Ok(Box::new(&self.0))
    }
}

fn keygen() -> Result<(), Error> {
    let mut key = [0; 32];
    fill_random(&mut key)?;
    println!("private key: {}", hex::encode(&key));
    println!("public key:  {}", PublicKey::of(&key));
    eprintln!(
        "\nFor tests, or run by the publisher on their own computer. Whoever has the private key\n\
         can publish updates. Keep it out of the repository, chats and logs."
    );
    Ok(())
}

#[cfg(windows)]
fn fill_random(bytes: &mut [u8]) -> Result<(), Error> {
    use windows::Win32::Security::Cryptography::{
        BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
    };
    // SAFETY: Writes into the slice, whose length it receives with it.
    unsafe { BCryptGenRandom(None, bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok()?;
    Ok(())
}

#[cfg(not(windows))]
fn fill_random(bytes: &mut [u8]) -> Result<(), Error> {
    File::open("/dev/urandom")?.read_exact(bytes)?;
    Ok(())
}
