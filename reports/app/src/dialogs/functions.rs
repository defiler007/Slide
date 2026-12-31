// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The functions that the window for a cell lists, by kind, as Slide's formula builder has them.
//! Others can be typed all the same.

use std::borrow::Cow;

use reports_cells::{NumberStyle, outline};

/// What functions are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Tags,
    Math,
    Count,
    Logic,
    Find,
    Text,
    Date,
    Money,
}

impl Kind {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Tags => "By tag",
            Self::Math => "Math",
            Self::Count => "Statistics",
            Self::Logic => "Conditions",
            Self::Find => "Lookup",
            Self::Text => "Text",
            Self::Date => "Dates",
            Self::Money => "Finance",
        }
    }
}

/// One function.
pub(super) struct Function {
    pub(super) kind: Kind,
    pub(super) name: &'static str,
    /// How it is used, with `,` between its values.
    sample: &'static str,
    /// What it does.
    pub(super) about: &'static str,
}

impl Function {
    /// How it is used, with what is between its values where numbers are written like this.
    pub(super) fn sample_in(&self, style: NumberStyle) -> Cow<'static, str> {
        match between(&style) {
            "," => self.sample.into(),
            other => self.sample.replace(',', other).into(),
        }
    }

    /// Whether it works with cells, or goes by nothing but what is typed.
    pub(super) fn takes_cells(&self) -> bool {
        self.kind != Kind::Tags && !matches!(self.name, "TODAY" | "DATE")
    }

    /// Whether there is nothing to put between its brackets.
    pub(super) fn is_whole(&self) -> bool {
        self.sample.ends_with("()")
    }
}

const fn function(
    kind: Kind,
    name: &'static str,
    sample: &'static str,
    about: &'static str,
) -> Function {
    Function {
        kind,
        name,
        sample,
        about,
    }
}

/// In the order they are listed in.
#[rustfmt::skip]
pub(super) const FUNCTIONS: &[Function] = &[
    function(Kind::Tags, "SUMTAG", "SUMTAG(\"Cash\")", "Adds up all cells that have a tag"),
    function(Kind::Tags, "COUNTTAG", "COUNTTAG(\"Cash\")", "Counts the cells that have a tag"),
    function(Kind::Tags, "TAGVALUE", "TAGVALUE(\"Materiality\")", "Gives the value of the one cell that has a tag"),
    function(Kind::Math, "SUM", "SUM(LOA!A1:A9)", "Adds up numbers"),
    function(Kind::Math, "ROUND", "ROUND(R1,2)", "Rounds to a number of decimals"),
    function(Kind::Math, "ROUNDUP", "ROUNDUP(R1,0)", "Rounds away from zero"),
    function(Kind::Math, "ROUNDDOWN", "ROUNDDOWN(R1,0)", "Rounds toward zero"),
    function(Kind::Math, "ABS", "ABS(R1)", "A number without its minus sign"),
    function(Kind::Math, "INT", "INT(R1)", "The whole number below"),
    function(Kind::Math, "MOD", "MOD(R1,12)", "What is left after a division"),
    function(Kind::Math, "SUMPRODUCT", "SUMPRODUCT(LOA!A1:A9,LOA!B1:B9)", "Multiplies columns row by row and adds up"),
    function(Kind::Count, "AVERAGE", "AVERAGE(LOA!A1:A9)", "The average of numbers"),
    function(Kind::Count, "COUNT", "COUNT(LOA!A1:A9)", "How many cells have a number"),
    function(Kind::Count, "COUNTA", "COUNTA(LOA!A1:A9)", "How many cells are filled in"),
    function(Kind::Count, "COUNTBLANK", "COUNTBLANK(LOA!A1:A9)", "How many cells are empty"),
    function(Kind::Count, "MIN", "MIN(LOA!A1:A9)", "The smallest number"),
    function(Kind::Count, "MAX", "MAX(LOA!A1:A9)", "The largest number"),
    function(Kind::Count, "MEDIAN", "MEDIAN(LOA!A1:A9)", "The number in the middle"),
    function(Kind::Count, "LARGE", "LARGE(LOA!A1:A9,2)", "The second, third… largest number"),
    function(Kind::Logic, "IF", "IF(R1>100,\"Yes\",\"No\")", "One value if something is true, another if not"),
    function(Kind::Logic, "AND", "AND(R1>0,R2>0)", "Whether all of these are true"),
    function(Kind::Logic, "OR", "OR(R1>0,R2>0)", "Whether any of these is true"),
    function(Kind::Logic, "NOT", "NOT(R1>0)", "The opposite: true becomes false"),
    function(Kind::Logic, "IFERROR", "IFERROR(R1/R2,0)", "Another value where a formula has an error"),
    function(Kind::Logic, "ISBLANK", "ISBLANK(R1)", "Whether a cell is empty"),
    function(Kind::Logic, "SUMIF", "SUMIF(LOA!A1:A9,\">100\")", "Adds up the numbers that meet a condition"),
    function(Kind::Logic, "SUMIFS", "SUMIFS(LOA!B1:B9,LOA!A1:A9,\"Yes\",LOA!B1:B9,\">100\")", "Adds up the numbers that meet several conditions"),
    function(Kind::Logic, "COUNTIF", "COUNTIF(LOA!A1:A9,\"Yes\")", "Counts the cells that meet a condition"),
    function(Kind::Find, "XLOOKUP", "XLOOKUP(\"Cash\",LOA!A1:A9,LOA!B1:B9)", "Finds a value in one column and gives that of another"),
    function(Kind::Find, "VLOOKUP", "VLOOKUP(\"Cash\",LOA!A1:C9,3,FALSE)", "Finds a value in the first column and gives that of a later one"),
    function(Kind::Find, "INDEX", "INDEX(LOA!A1:C9,2,3)", "The value at a row and column of some cells"),
    function(Kind::Find, "MATCH", "MATCH(\"Cash\",LOA!A1:A9,0)", "At which place a value is"),
    function(Kind::Find, "CHOOSE", "CHOOSE(R1,\"Low\",\"High\")", "The first, second… of the values that follow"),
    function(Kind::Text, "CONCAT", "CONCAT(R1,\" \",R2)", "Joins texts"),
    function(Kind::Text, "TEXTJOIN", "TEXTJOIN(\" - \",TRUE,LOA!A1:A9)", "Joins texts with a sign between them"),
    function(Kind::Text, "LEFT", "LEFT(R1,3)", "The first letters of a text"),
    function(Kind::Text, "RIGHT", "RIGHT(R1,3)", "The last letters of a text"),
    function(Kind::Text, "MID", "MID(R1,2,3)", "Letters from the middle of a text"),
    function(Kind::Text, "LEN", "LEN(R1)", "How long a text is"),
    function(Kind::Text, "TRIM", "TRIM(R1)", "A text without needless spaces"),
    function(Kind::Text, "UPPER", "UPPER(R1)", "A text in capital letters"),
    function(Kind::Text, "SUBSTITUTE", "SUBSTITUTE(R1,\"old\",\"new\")", "Replaces words in a text"),
    function(Kind::Date, "TODAY", "TODAY()", "The date of today"),
    function(Kind::Date, "DATE", "DATE(2026,12,31)", "A date from its year, month and day"),
    function(Kind::Date, "YEAR", "YEAR(R1)", "The year of a date"),
    function(Kind::Date, "MONTH", "MONTH(R1)", "The month of a date"),
    function(Kind::Date, "DAY", "DAY(R1)", "The day of a date"),
    function(Kind::Date, "EDATE", "EDATE(R1,3)", "The same day some months later"),
    function(Kind::Date, "EOMONTH", "EOMONTH(R1,0)", "The last day of a month"),
    function(Kind::Date, "NETWORKDAYS", "NETWORKDAYS(R1,R2)", "The working days between two dates"),
    function(Kind::Money, "PMT", "PMT(5%/12,60,-10000)", "The regular payment of a loan"),
    function(Kind::Money, "PV", "PV(5%,10,-1000)", "What later payments are worth today"),
    function(Kind::Money, "FV", "FV(5%,10,-1000)", "What regular payments grow to"),
    function(Kind::Money, "NPV", "NPV(5%,LOA!A1:A9)", "What a row of cash flows is worth today"),
    function(Kind::Money, "IRR", "IRR(LOA!A1:A9)", "The return of a row of cash flows"),
];

/// The function that the byte `at` of a formula is between the brackets of, if it is one of those
/// that are listed. The formula need not be finished.
pub(super) fn around(typed: &str, at: usize, style: &NumberStyle) -> Option<&'static Function> {
    let mut open = Vec::new();
    let mut before = "";
    for token in outline(typed, style) {
        if token.at.end > at {
            break;
        }
        let word = &typed[token.at];
        match word {
            "(" | "{" => open.push(before),
            ")" | "}" => {
                open.pop();
            }
            _ => {}
        }
        before = word;
    }
    // Brackets of their own are part of what they are in.
    let is_name = |word: &&str| word.starts_with(char::is_alphabetic);
    let name = open.into_iter().rfind(is_name)?;
    FUNCTIONS
        .iter()
        .find(|function| function.name.eq_ignore_ascii_case(name))
}

/// What a click puts in the formula between its values.
pub(super) const SIGNS: [&str; 15] = [
    "+", "-", "*", "/", "^", "%", "(", ")", "=", "<>", "<", ">", "<=", ">=", "&",
];

/// What is between the values of a function.
pub(super) const fn between(style: &NumberStyle) -> &'static str {
    if style.decimal == ',' { ";" } else { "," }
}

#[cfg(test)]
mod tests {
    use reports_cells::{Names, Report};

    use super::*;

    #[test]
    fn each_function_is_one_that_formulas_know() {
        let names = Names::new(&Report::default(), None, &NumberStyle::default());
        for function in FUNCTIONS {
            let sample = function.sample_in(NumberStyle::default());
            assert!(
                sample.starts_with(&format!("{}(", function.name)),
                "{sample}"
            );
            assert!(!function.about.is_empty());
            // The cells of the sample are not there. All else has to be right.
            let mut filled = format!("={sample}");
            for (cells, with) in [
                ("LOA!A1:A9", "1"),
                ("LOA!B1:B9", "1"),
                ("LOA!A1:C9", "1"),
                ("R1", "1"),
                ("R2", "1"),
            ] {
                filled = filled.replace(cells, with);
            }
            if function.kind != Kind::Tags {
                assert!(names.read(&filled).is_ok(), "{filled}");
            }
        }
        let greek = NumberStyle {
            decimal: ',',
            ..NumberStyle::default()
        };
        let round = FUNCTIONS.iter().find(|function| function.name == "ROUND");
        let sample = round.map(|round| round.sample_in(greek));
        assert_eq!(sample.as_deref(), Some("ROUND(R1;2)"));
    }

    #[test]
    fn the_function_around_the_caret_is_the_nearest() {
        // The caret is at the `|`.
        for (typed, name) in [
            ("=ROUND(|)", Some("ROUND")),
            ("=round(R1,|", Some("ROUND")),
            ("=ROUND((R1+|", Some("ROUND")),
            ("=IF(SUM(R1,|),1)", Some("SUM")),
            ("=IF(SUM(R1)|,1)", Some("IF")),
            ("=IF(R1=\"(\",|)", Some("IF")),
            ("=ROUND(R1,2)|", None),
            ("=|ROUND(R1,2)", None),
            ("=(R1+|)", None),
            // Of one that is not listed nothing is known, and it is not that around it.
            ("=IF(LOG10(|))", None),
            ("|", None),
        ] {
            let at = typed.find('|').unwrap_or_default();
            let found = around(&typed.replace('|', ""), at, &NumberStyle::default());
            assert_eq!(found.map(|found| found.name), name, "{typed}");
        }
    }
}
