use crate::{
    ARCHITECTURE, Manifest, PROGRAM, PackageError, PackedFile, PublicKey, Release, Sha256,
};
use ed25519_dalek::{Signer, SigningKey};

const KEY: [u8; 32] = [7; 32];
const OTHER: [u8; 32] = [8; 32];

/// Files of one byte that follow each other.
fn manifest(paths: &[&str]) -> Manifest {
    let file = |(offset, path): (u64, &&str)| PackedFile {
        path: (*path).to_owned(),
        size: 1,
        sha256: Sha256([0; 32]),
        offset,
        packed: 1,
    };
    Manifest {
        version: "1.2.0".parse().unwrap(),
        architecture: ARCHITECTURE.to_owned(),
        notes: None,
        files: (0..).zip(paths).map(file).collect(),
    }
}

fn text(manifest: &Manifest) -> String {
    serde_json::to_string(manifest).unwrap()
}

fn is_damaged(manifest: &Manifest) -> bool {
    matches!(manifest.check(), Err(PackageError::Damaged(_)))
}

/// The error for an envelope with this text and signature.
fn refusal(manifest: &str, signature: &[u8]) -> PackageError {
    let envelope =
        serde_json::json!({ "manifest": manifest, "signature": crate::hex::encode(signature) });
    Release::open(envelope.to_string().as_bytes(), &[PublicKey::of(&KEY)]).unwrap_err()
}

#[test]
fn a_signed_release_opens_with_one_of_the_keys() {
    let manifest = manifest(&[PROGRAM, "ui/index.html"]);
    let envelope = Release::sign(&text(&manifest), &KEY).unwrap();
    let (key, other) = (PublicKey::of(&KEY), PublicKey::of(&OTHER));
    let release = Release::open(&envelope, &[other, key]).unwrap();
    assert_eq!(release.manifest(), &manifest);
    assert_eq!(release.envelope(), envelope);
    for keys in [&[][..], &[other]] {
        let error = Release::open(&envelope, keys).unwrap_err();
        assert!(matches!(error, PackageError::Signature));
    }
}

#[test]
fn a_changed_release_does_not_open() {
    let signed = text(&manifest(&[PROGRAM]));
    let envelope: serde_json::Value =
        serde_json::from_slice(&Release::sign(&signed, &KEY).unwrap()).unwrap();
    let signature: [u8; 64] = crate::hex::decode(envelope["signature"].as_str().unwrap()).unwrap();

    let changed = signed.replace("1.2.0", "1.3.0");
    assert!(matches!(
        refusal(&changed, &signature),
        PackageError::Signature
    ));
    // The signature comes first: nobody else gets to choose what is parsed.
    assert!(matches!(refusal("{", &signature), PackageError::Signature));
    for index in 0..signature.len() {
        let mut signature = signature;
        signature[index] ^= 1;
        assert!(matches!(
            refusal(&signed, &signature),
            PackageError::Signature
        ));
    }
    assert!(matches!(
        refusal(&signed, &signature[..63]),
        PackageError::Signature
    ));
}

#[test]
fn a_signature_for_something_else_does_not_count() {
    let signed = text(&manifest(&[PROGRAM]));
    let signature = SigningKey::from_bytes(&KEY).sign(signed.as_bytes());
    assert!(matches!(
        refusal(&signed, &signature.to_bytes()),
        PackageError::Signature
    ));
}

#[test]
fn a_key_that_fits_any_text_is_no_key() {
    // With the neutral element as key, this one signature is valid for everything.
    let mut neutral = [0; 32];
    neutral[0] = 1;
    let mut signature = [0; 64];
    signature[0] = 1;
    let envelope = serde_json::json!({
        "manifest": text(&manifest(&[PROGRAM])),
        "signature": crate::hex::encode(&signature),
    });
    let key = ed25519_dalek::VerifyingKey::from_bytes(&neutral).unwrap();
    let signed = ed25519_dalek::Signature::from_bytes(&signature);
    ed25519_dalek::Verifier::verify(&key, b"anything", &signed).unwrap();
    let error = Release::open(envelope.to_string().as_bytes(), &[PublicKey(neutral)]).unwrap_err();
    assert!(matches!(error, PackageError::Signature));
}

#[test]
fn text_that_is_no_release_is_damaged() {
    for text in ["", "{}", "[]", r#"{"manifest":1,"signature":""}"#] {
        let error = Release::open(text.as_bytes(), &[PublicKey::of(&KEY)]).unwrap_err();
        assert!(matches!(error, PackageError::Damaged(_)), "{text}");
    }
    assert!(matches!(
        Release::sign("{}", &KEY),
        Err(PackageError::Damaged(_))
    ));
}

#[test]
fn only_plain_paths_are_accepted() {
    let long = "a".repeat(201);
    for path in [
        "",
        "/a",
        "//server/share/a",
        "a/",
        "a//b",
        ".",
        "..",
        "../a",
        "a/../../b",
        "a/./b",
        "a\\b",
        "..\\a",
        "C:a",
        "C:/a",
        "a:stream",
        "a.",
        "a./b",
        "a ",
        "a /b",
        "con",
        "NUL.txt",
        "ui/aux.js",
        "Com1",
        "lpt9.log",
        "com0/a",
        "GOODFI~1.EXE",
        "a*",
        "a?",
        "a|b",
        "a\0",
        "a\n",
        "é",
        "release.json",
        "RELEASE.JSON",
        "confirmed",
        "Release.json/a",
        &long,
    ] {
        assert!(is_damaged(&manifest(&[PROGRAM, path])), "{path:?}");
    }
    let accepted = manifest(&[
        PROGRAM,
        "ui/assets/index-B_x3.min.js",
        ".notice",
        "console.js",
        "com10",
        "ui/release.json",
    ]);
    accepted.check().unwrap();
}

#[test]
fn a_path_is_there_once() {
    assert!(is_damaged(&manifest(&[
        PROGRAM, "ui/a.js", "ui/b.js", "UI/A.js"
    ])));
    assert!(is_damaged(&manifest(&[PROGRAM, "Ui/a/b.js", "ui"])));
    assert!(is_damaged(&manifest(&[PROGRAM, "ui/a", "ui/A/b.js"])));
    manifest(&[PROGRAM, "ui/a", "ui/ab/c"]).check().unwrap();
}

#[test]
fn a_manifest_must_be_plausible() {
    let good = manifest(&[PROGRAM, "b", "c"]);
    good.check().unwrap();
    assert!(is_damaged(&manifest(&["ui/index.html"])), "no program");

    let refuse = |what: &str, change: fn(&mut Manifest)| {
        let mut manifest = good.clone();
        change(&mut manifest);
        assert!(is_damaged(&manifest), "{what}");
    };
    refuse("build", |m| m.version = "1.2.0+2".parse().unwrap());
    refuse("architecture", |m| m.architecture = "x86".into());
    refuse("long", |m| {
        m.version = format!("1.2.0-{}", "a".repeat(56)).parse().unwrap();
    });
    refuse("notes", |m| m.notes = Some("file:///a".into()));
    refuse("overlap", |m| m.files[0].packed = 2);
    refuse("same place", |m| m.files[2].offset = 1);
    refuse("nothing packed", |m| m.files[1].packed = 0);
    refuse("beyond", |m| m.files[2].offset = u64::MAX);
    refuse("large", |m| m.files[0].size = 1 << 30);
    refuse("large package", |m| m.files[2].packed = 1 << 30);
    refuse("sum", |m| {
        m.files[0].size = u64::MAX;
        m.files[1].size = u64::MAX;
    });
}
