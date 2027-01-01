// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Slide projects: a folder on disk with a `.slide` entry file, `.list` checklists, and
//! `.slide-data` for members and history.
//!
//! Checklists keep their answers in the same `.list` file as the steps. A save re-reads the
//! latest file, merges only the steps the caller changed, and writes the file back. Two people
//! editing different steps both keep their work; the same step changed under a save is a
//! conflict and the caller's draft is left untouched.

mod account;
mod changed;
mod error;
mod format;
mod ids;
mod lock;
mod rules;
mod store;
mod table;
mod version;

pub use account::account_name;
pub use error::Error;
pub use format::{
    Answer, AnswerType, AnswerValue, Archived, Checklist, ChecklistRight, ChecklistRights,
    FORMAT_VERSION, Group, ItemOrigin, LibraryInfo, LibraryOrigin, ListVersion, Member,
    MemberStatus, NO_EXCEPTIONS, Origins, PROJECT_FORMAT, PartVersion, Password, ProjectDetails,
    ProjectFile, ProjectPolicies, ProjectState, ProjectTag, Release, Role, RuleWhen, SEE_COMMENT,
    SignOff, SignRole, SignRules, Step, StepRule, TagOrigin,
};
pub use rules::{
    CircleLink, Placed, Reason, Shown, Verdict, can_match, circles, for_groups, reasons,
    reasons_for_cell, reasons_for_tags, rule_matches, ruled,
};
pub use store::ItemSignOff;
pub use store::StepRef;
pub use store::TABLE_TOO_LARGE;
pub use store::follow_capitals;
pub use store::{
    Actor, LIBRARY_EXT, OpenProject, SaveOutcome, StepPatch, TagUses, add_file, add_group,
    add_step, add_table_step, adopt_dropped_lists, approve_member, attach_signed,
    can_change_structure, can_edit_checklist, can_use_library, check_delete, check_leaving,
    check_password, checklists_in, checklists_with_results, clear_list_open, clear_open_for_pid,
    copy_checklist, copy_item, copy_items, create_checklist, create_file, create_folder,
    create_project, create_project_with, delete_group, delete_item, delete_project_tag,
    delete_steps, docs_dir, docs_fingerprint, find_project_root, first_come, hold_list,
    is_list_path, is_slide_path, item_is_busy, landing_index, list_checklists, list_held,
    list_is_open, list_is_open_elsewhere, list_libraries, list_tree, load_checklist, load_history,
    load_project, load_signoffs, mark_list_open, move_group, move_item, move_step, name_stem,
    note_deleted, note_project_open, open_project, place_arrived, place_group, place_item,
    place_step, project_steps, read_list, release_list, rename_group, rename_item, request_role,
    reseal_project_open, reseal_project_opens, restore_deleted, restore_steps, save_answers,
    save_details, save_project_tag, save_setup, save_sign_rules, scan_documents, scan_integrity,
    scan_integrity_counted, scan_integrity_progress, set_checklist_title, set_file_tags,
    set_group_rules, set_group_tags, set_member_role, set_password, set_sign_mark, set_signoff,
    set_step_rules, set_step_tags, slide_file, stamp_new_files, steps_in, tag_uses, update_step,
};
pub use store::{
    ChangeKind, ItemKind, ItemVersion, LibraryChange, LibrarySummary, MarkFile, MarkRefused,
    Published, check_library_name, create_library, duplicate_library, forget_trial, hold_trial,
    item_version, join_library, libraries, library_changes, publish_library, release_trial,
    rename_library, save_library_info, set_up_library, show_trial,
};
pub use store::{Checklists, clear_leftovers, late_history, write_late_history};
pub use store::{
    Cut, CutRule, ImportInto, Imported, LeftBehind, LibraryStock, Need, Pick, add_missing,
    cut_rules, import_items, import_library, item_origin, read_library,
};
pub use store::{
    DeletedMarks, DeletedStep, DocumentScan, HistoryCache, HowChanged, ItemIntegrity, TreeItem,
};
pub use store::{
    Difference, Differs, compare_versions, conflict_of, conflicted_copy_of, conflicted_records,
    correct_name,
};
pub use store::{Edited, edit_table, keep_before_delete, replace_table, set_cell_tags, set_table};
pub use store::{
    Field, FieldNews, Held, ItemNews, LibraryNews, PartNews, Picks, RuleAt, RuleIssue, Take,
    UpdatePreview, Updated, Value, apply_update, library_news, link_by_name, preview_update,
    tags_over,
};
pub use store::{
    HistoryEvent, ProjectSummary, archive_project, checks_lost, forget_missing, holds_key,
    list_is_locked, locked_lists, may_archive, may_unlock, missing_files, project_summary,
    rebuild_checks, unlock_checklist, was_checklist,
};
pub use store::{ListChange, recorded, take_back};
pub use store::{
    NewCode, Renumber, clean_code_begin, code_begin, new_codes, recommended_code, renumber_steps,
};
pub use store::{OtherNumber, other_numbers, save_numbers};
pub use table::{
    ANSWER, AddedRow, Align, BadFormula, Book, Brought, CellId, CellKind, Change, CopiedSheet,
    DateOrder, Fault, Figure, FrozenCell, Gone, Grid, GridCell, GridColumn, GridRow, Hidden, Leaf,
    Lost, LostCell, MAX_COLUMNS, MAX_ROWS, Moved, NumberStyle, OpenCell, Paint, Part, Pasted,
    Preset, Results, Setup, Shape, Spot, Table, TableCell, TableColumn, TableEdit, TableEntries,
    TableRow, TagFigures, Tagged, Token, Went, answer_cell, answer_figure, choice_word,
    clipboard_cells, clipboard_text, column_name, goes_by_time, in_latin, is_before_tag,
    is_formula, is_truth, outline, tags_in,
};
pub use version::{NotVersion, Version};

/// Hidden folder Slide keeps beside the visible project tree.
pub const DATA_DIR: &str = ".slide-data";
/// Folder that holds every project document and folder, beside the `.slide` file.
pub const DOCS_DIR: &str = ".slide-docs";
/// Sign-off rules exported from a project, kept beside its `.slide` file.
pub const SIGN_RULES_FILE: &str = "sign-rules.json";
/// Project members, roles and policies.
pub const PROJECT_STATE: &str = "project.json";
/// Who signed what, in [`DATA_DIR`].
pub const SIGNOFFS_FILE: &str = "signoff.json";
/// The results that signed checklists keep, in [`DATA_DIR`].
pub const FROZEN_FILE: &str = "frozen.json";
/// Append-only history events, one JSON file each.
pub const HISTORY_DIR: &str = "history";
/// Short-lived lock files used only while a save is published.
pub const LOCKS_DIR: &str = "locks";
/// Markers for checklists a user currently has open.
pub const OPEN_DIR: &str = "open";
