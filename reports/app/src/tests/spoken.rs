// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What a screen reader is told of the cells, which only the eye sees on the page.

use egui::Key;
use serde_json::json;

use crate::testing::{Client, Window, me};

const ALPHA: &str = "PLA-101  Name of the client  →  Alpha";

/// What is read out of a cell now.
fn told(window: &mut Window) -> Vec<String> {
    let tree = window.tree();
    let values = tree.keys().into_iter();
    values
        .filter_map(|key| tree.value_of(key))
        .filter(|value| value.contains(" cell: "))
        .map(str::to_owned)
        .collect()
}

/// Waits until nothing is read out of a cell any more.
fn wait_for_silence(window: &mut Window) {
    window.wait("the last one to go", |window| told(window).is_empty());
}

#[test]
fn a_cell_says_what_it_is_when_the_caret_comes_to_it() {
    let client = Client::new();
    let mut window = Window::new();
    window.save_as(&client.report());
    window.write("The name is ");
    assert!(told(&mut window).is_empty(), "there is no cell");
    window.link(ALPHA);
    window.wait("the value", |window| window.overview().is_read);
    window.wait("the first time", |window| !told(window).is_empty());
    assert_eq!(
        told(&mut window),
        ["Linked cell: R1: Receivables · PLA-101"]
    );
    // It is told of once, not as long as the caret is there.
    wait_for_silence(&mut window);
    window.press(Key::Home);
    assert!(told(&mut window).is_empty());
    window.press(Key::End);
    assert_eq!(told(&mut window).len(), 1, "it came back");
    wait_for_silence(&mut window);

    // What is wrong with it is told too.
    window.press(Key::Home);
    arke_project::delete_steps(&client.path, std::slice::from_ref(&client.text), &me()).unwrap();
    window.wait("the step to go", |window| {
        !window.overview().look_at.is_empty()
    });
    window.press(Key::End);
    let now = told(&mut window).concat();
    assert!(
        now.contains("The step is no longer in the checklist."),
        "{now}"
    );
    assert!(now.contains("the last value that was known"), "{now}");
}

/// It comes while the keys are in the field of the formula.
#[test]
fn what_is_wrong_with_a_formula_is_told_as_it_is_typed() {
    let client = Client::new();
    let mut window = Window::new();
    window.save_as(&client.report());
    window.ask("slide.insert");
    for (typed, fault) in [
        ("1+1", None),
        (
            "NOPE(1)",
            Some("The formula has a function that is not known."),
        ),
    ] {
        window.write_over(typed);
        window.settle();
        let tree = window.tree();
        let mut said = tree.update().nodes.iter().filter_map(|(_, node)| {
            node.live()?;
            node.value().filter(|text| text.starts_with("The formula"))
        });
        assert_eq!(said.next(), fault, "{typed}");
    }
}

#[test]
fn a_formula_and_a_lock_are_told_of() {
    let client = Client::new();
    let mut window = Window::new();
    window.save_as(&client.report());
    window.ask("slide.insert");
    window.write("1/0");
    window.click("Insert");
    window.wait("the result", |window| window.overview().is_read);
    window.wait("what it is", |window| !told(window).is_empty());
    let now = told(&mut window).concat();
    assert!(now.starts_with("Formula cell: "), "{now}");
    assert!(now.contains("it divides by zero"), "{now}");
    wait_for_silence(&mut window);
    window.ask("slide.properties");
    window.click_box("Locked");
    window.click("Change");
    window.run("text.insert", json!({"text": " and more"}));
    window.press(Key::Home);
    window.wait("the lock", |window| {
        told(window).concat().contains(". Locked")
    });
}
