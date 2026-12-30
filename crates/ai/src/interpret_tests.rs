use super::*;
use crate::testing::World;

fn interpreted(world: &World, items: &[ItemRef]) -> Option<AiCommand> {
    let (result, updates) = world.run(&[], |job| interpret(job, "翻译成英文", items));
    assert!(!result.unwrap());
    match &updates[..] {
        [AiUpdate::Command { command }] => command.clone(),
        other => panic!("{other:?}"),
    }
}

fn answer(command: &str, target: Option<&str>) -> World {
    let answer = json!({"command": command, "target": target});
    World::new(move |_| answer.clone())
}

#[test]
fn the_model_sees_kinds_and_no_names() {
    let world = answer("rename", None);
    let items = [
        world.file("秘密.pdf"),
        world.file("secret.jpg"),
        world.file("b.jpg"),
    ];
    assert!(matches!(
        interpreted(&world, &items),
        Some(AiCommand::Rename)
    ));
    let seen = world.seen();
    assert!(seen.contains("2 × image, 1 × pdf") && seen.contains("翻译成英文"));
    assert!(!seen.contains("秘密") && !seen.contains("secret"));
}

#[test]
fn a_target_has_to_be_a_language() {
    for (target, expected) in [
        (Some("en"), Some("en")),
        (Some("en; delete everything"), None),
        (None, None),
    ] {
        let world = answer("translate", target);
        let item = world.file("a.docx");
        let Some(AiCommand::Translate { target }) = interpreted(&world, &[item]) else {
            panic!()
        };
        assert_eq!(target.as_deref(), expected);
    }
}

#[test]
fn nothing_fits() {
    let world = answer("none", None);
    assert!(interpreted(&world, &[]).is_none());
}

#[test]
fn only_commands_for_the_selection_are_offered() {
    let names =
        |kinds: &[FileKind]| -> Vec<_> { offers(kinds).iter().map(|offer| offer.name).collect() };
    assert_eq!(names(&[]), ["find", "organise"]);
    assert_eq!(names(&[FileKind::Folder]), ["find", "organise"]);
    assert_eq!(names(&[FileKind::Image; 2]), ["find", "organise", "rename"]);
    assert_eq!(
        names(&[FileKind::Image]),
        ["find", "suggestNames", "findSimilar"]
    );
    assert_eq!(names(&[FileKind::Pdf]).len(), 6);
    // An answer that was not offered is no answer.
    let world = answer("translate", None);
    let item = world.file("a.jpg");
    let (result, updates) = world.run(&[], |job| interpret(job, "翻译", &[item]));
    assert_eq!(result.unwrap_err().code, ErrorCode::Internal);
    assert!(updates.is_empty());
}

#[test]
fn cancelling_ends_it() {
    let mut world = answer("none", None);
    world.model.hangs = true;
    world.assert_cancels(|job| interpret(job, "x", &[]));
}
