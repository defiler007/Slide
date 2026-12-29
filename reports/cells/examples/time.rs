// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! How long a project takes to read. Changes nothing in it.
//! `cargo run --example time -- <project folder>`

use std::time::Instant;

fn main() {
    let Some(root) = std::env::args_os().nth(1) else {
        return;
    };
    for _ in 0..5 {
        let start = Instant::now();
        match reports_cells::Snapshot::read(root.as_ref()) {
            Ok(read) => {
                let (lists, steps) = read.lists().fold((0, 0), |(lists, steps), list| {
                    let more: usize = list.groups.iter().map(|group| group.steps.len()).sum();
                    (lists + 1, steps + more)
                });
                println!("{lists} lists, {steps} steps in {:?}", start.elapsed());
            }
            Err(why) => println!("cannot be read: {why}"),
        }
    }
}
