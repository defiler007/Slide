// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The functions that the formula builder lists, by kind. Others can be typed all the same.

use std::borrow::Cow;

use arke_project::NumberStyle;

/// What functions are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Math,
    Count,
    Logic,
    Find,
    Tags,
    Text,
    Date,
    Money,
}

impl Kind {
    pub(super) fn label(self) -> String {
        match self {
            Self::Math => t!("table.kind_math"),
            Self::Count => t!("table.kind_count"),
            Self::Logic => t!("table.kind_logic"),
            Self::Find => t!("table.kind_find"),
            Self::Tags => t!("project.step_tags"),
            Self::Text => t!("table.kind_text"),
            Self::Date => t!("table.kind_date"),
            Self::Money => t!("table.kind_money"),
        }
        .into_owned()
    }
}

/// One function.
pub(super) struct Function {
    pub(super) kind: Kind,
    pub(super) name: &'static str,
    /// How it is used, with `,` between its values.
    sample: &'static str,
    /// What it does, in the language of the interface.
    pub(super) about: fn() -> Cow<'static, str>,
}

impl Function {
    /// How it is used, with what is between its values where numbers are written like this.
    pub(super) fn sample_in(&self, style: &NumberStyle) -> String {
        if style.decimal == ',' {
            self.sample.replace(',', ";")
        } else {
            self.sample.to_owned()
        }
    }
}

const fn function(
    kind: Kind,
    name: &'static str,
    sample: &'static str,
    about: fn() -> Cow<'static, str>,
) -> Function {
    Function {
        kind,
        name,
        sample,
        about,
    }
}

/// In the order they are listed in.
pub(super) const FUNCTIONS: &[Function] = &[
    function(Kind::Math, "SUM", "SUM(A1:A9)", || t!("table.fn_sum")),
    function(Kind::Math, "ROUND", "ROUND(A1,2)", || t!("table.fn_round")),
    function(Kind::Math, "ROUNDUP", "ROUNDUP(A1,0)", || {
        t!("table.fn_roundup")
    }),
    function(Kind::Math, "ROUNDDOWN", "ROUNDDOWN(A1,0)", || {
        t!("table.fn_rounddown")
    }),
    function(Kind::Math, "ABS", "ABS(A1)", || t!("table.fn_abs")),
    function(Kind::Math, "INT", "INT(A1)", || t!("table.fn_int")),
    function(Kind::Math, "MOD", "MOD(A1,12)", || t!("table.fn_mod")),
    function(Kind::Math, "SUMPRODUCT", "SUMPRODUCT(A1:A9,B1:B9)", || {
        t!("table.fn_sumproduct")
    }),
    function(Kind::Count, "AVERAGE", "AVERAGE(A1:A9)", || {
        t!("table.fn_average")
    }),
    function(Kind::Count, "COUNT", "COUNT(A1:A9)", || {
        t!("table.fn_count")
    }),
    function(Kind::Count, "COUNTA", "COUNTA(A1:A9)", || {
        t!("table.fn_counta")
    }),
    function(Kind::Count, "COUNTBLANK", "COUNTBLANK(A1:A9)", || {
        t!("table.fn_countblank")
    }),
    function(Kind::Count, "MIN", "MIN(A1:A9)", || t!("table.fn_min")),
    function(Kind::Count, "MAX", "MAX(A1:A9)", || t!("table.fn_max")),
    function(Kind::Count, "MEDIAN", "MEDIAN(A1:A9)", || {
        t!("table.fn_median")
    }),
    function(Kind::Count, "LARGE", "LARGE(A1:A9,2)", || {
        t!("table.fn_large")
    }),
    function(Kind::Logic, "IF", "IF(A1>100,\"Yes\",\"No\")", || {
        t!("table.fn_if")
    }),
    function(Kind::Logic, "AND", "AND(A1>0,B1>0)", || t!("table.fn_and")),
    function(Kind::Logic, "OR", "OR(A1>0,B1>0)", || t!("table.fn_or")),
    function(Kind::Logic, "NOT", "NOT(A1>0)", || t!("table.fn_not")),
    function(Kind::Logic, "IFERROR", "IFERROR(A1/B1,0)", || {
        t!("table.fn_iferror")
    }),
    function(Kind::Logic, "ISBLANK", "ISBLANK(A1)", || {
        t!("table.fn_isblank")
    }),
    function(Kind::Logic, "SUMIF", "SUMIF(A1:A9,\">100\")", || {
        t!("table.fn_sumif")
    }),
    function(
        Kind::Logic,
        "SUMIFS",
        "SUMIFS(B1:B9,A1:A9,\"Yes\",B1:B9,\">100\")",
        || t!("table.fn_sumifs"),
    ),
    function(Kind::Logic, "COUNTIF", "COUNTIF(A1:A9,\"Yes\")", || {
        t!("table.fn_countif")
    }),
    function(
        Kind::Find,
        "XLOOKUP",
        "XLOOKUP(\"Cash\",A1:A9,B1:B9)",
        || t!("table.fn_xlookup"),
    ),
    function(
        Kind::Find,
        "VLOOKUP",
        "VLOOKUP(\"Cash\",A1:C9,3,FALSE)",
        || t!("table.fn_vlookup"),
    ),
    function(Kind::Find, "INDEX", "INDEX(A1:C9,2,3)", || {
        t!("table.fn_index")
    }),
    function(Kind::Find, "MATCH", "MATCH(\"Cash\",A1:A9,0)", || {
        t!("table.fn_match")
    }),
    function(Kind::Find, "CHOOSE", "CHOOSE(A1,\"Low\",\"High\")", || {
        t!("table.fn_choose")
    }),
    function(Kind::Tags, "SUMTAG", "SUMTAG(\"Cash\")", || {
        t!("table.fn_sumtag")
    }),
    function(Kind::Tags, "COUNTTAG", "COUNTTAG(\"Cash\")", || {
        t!("table.fn_counttag")
    }),
    function(Kind::Tags, "TAGVALUE", "TAGVALUE(\"Materiality\")", || {
        t!("table.fn_tagvalue")
    }),
    function(Kind::Text, "CONCAT", "CONCAT(A1,\" \",B1)", || {
        t!("table.fn_concat")
    }),
    function(
        Kind::Text,
        "TEXTJOIN",
        "TEXTJOIN(\" - \",TRUE,A1:A9)",
        || t!("table.fn_textjoin"),
    ),
    function(Kind::Text, "LEFT", "LEFT(A1,3)", || t!("table.fn_left")),
    function(Kind::Text, "RIGHT", "RIGHT(A1,3)", || t!("table.fn_right")),
    function(Kind::Text, "MID", "MID(A1,2,3)", || t!("table.fn_mid")),
    function(Kind::Text, "LEN", "LEN(A1)", || t!("table.fn_len")),
    function(Kind::Text, "TRIM", "TRIM(A1)", || t!("table.fn_trim")),
    function(Kind::Text, "UPPER", "UPPER(A1)", || t!("table.fn_upper")),
    function(
        Kind::Text,
        "SUBSTITUTE",
        "SUBSTITUTE(A1,\"old\",\"new\")",
        || t!("table.fn_substitute"),
    ),
    function(Kind::Date, "TODAY", "TODAY()", || t!("table.fn_today")),
    function(Kind::Date, "DATE", "DATE(2026,12,31)", || {
        t!("table.fn_date")
    }),
    function(Kind::Date, "YEAR", "YEAR(A1)", || t!("table.fn_year")),
    function(Kind::Date, "MONTH", "MONTH(A1)", || t!("table.fn_month")),
    function(Kind::Date, "DAY", "DAY(A1)", || t!("table.fn_day")),
    function(Kind::Date, "EDATE", "EDATE(A1,3)", || t!("table.fn_edate")),
    function(Kind::Date, "EOMONTH", "EOMONTH(A1,0)", || {
        t!("table.fn_eomonth")
    }),
    function(Kind::Date, "NETWORKDAYS", "NETWORKDAYS(A1,B1)", || {
        t!("table.fn_networkdays")
    }),
    function(Kind::Money, "PMT", "PMT(5%/12,60,-10000)", || {
        t!("table.fn_pmt")
    }),
    function(Kind::Money, "PV", "PV(5%,10,-1000)", || t!("table.fn_pv")),
    function(Kind::Money, "FV", "FV(5%,10,-1000)", || t!("table.fn_fv")),
    function(Kind::Money, "NPV", "NPV(5%,A1:A9)", || t!("table.fn_npv")),
    function(Kind::Money, "IRR", "IRR(A1:A9)", || t!("table.fn_irr")),
];

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a test may stop at the first thing")]

    use arke_project::{Actor, Book, answer_cell};

    use super::*;

    #[test]
    fn slide_knows_every_function_that_is_listed() {
        let dir = tempfile::tempdir().unwrap();
        let me = Actor {
            account: "maria".into(),
            name: "Maria".into(),
            initials: "MA".into(),
        };
        let root = arke_project::create_project(dir.path(), "Client", &me).unwrap();
        let docs = arke_project::docs_dir(&root.root);
        let path = arke_project::create_checklist(&root.root, &docs, "Plan", &me).unwrap();
        let list = arke_project::add_table_step(&path, None, 4, 9, &me).unwrap();
        let step = list.groups.last().unwrap().steps.last().unwrap();
        let row = &step.grid(None).unwrap().rows[0];
        let cell = &row.cells[3].id;
        assert_ne!(*cell, answer_cell());
        let tags = [(1, "Cash"), (2, "Materiality")];
        let book = Book::of_lists([&list]).with_tag_names(tags);
        let mut names = std::collections::HashSet::new();
        for function in FUNCTIONS {
            assert!(
                names.insert(function.name),
                "{} is there twice",
                function.name
            );
            assert!(
                !(function.about)().contains("table.fn_"),
                "{}",
                function.name
            );
            for decimal in ['.', ','] {
                let style = NumberStyle {
                    decimal,
                    ..NumberStyle::default()
                };
                let sample = function.sample_in(&style);
                let read = book.read(&step.id, cell, &format!("={sample}"), &style);
                assert!(read.is_ok(), "{sample}: {read:?}");
            }
        }
    }
}
