// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Limits for formulas that would never come to an end, or take all memory.
//!
//! Some functions of the engine count up to a number they get, however large it is, and a LAMBDA
//! that calls itself ends the program. What a number is shows only as the formula is worked out: it
//! can come from any cell. So the limits are put in the formula, once the engine has read it:
//! `FACT(A1)` is worked out as `FACT(IF(A1+0>=171,#NUM!,A1))`.
//!
//! Most formulas have nothing of this and stay as they are. What gets past the limits is given up:
//! see `stoppable`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

use ironcalc_base::Model;
use ironcalc_base::expressions::parser::{NamedVariable, Node, new_parser_english};
use ironcalc_base::expressions::token::Error;
use ironcalc_base::expressions::types::CellReferenceRC;
use ironcalc_base::language::get_default_language;

use super::alike::as_excel;
use super::held::{Cells, truths};

/// The error of what takes too much. The engine has it, but never gives it itself.
const TOO_MUCH: Node = Node::ErrorKind(Error::NULL);

/// What takes the place of a value that a function gets, by the function and the place of the
/// value, from 0. `{1}` is the value in place 1, `{*}` are all of them, and `[1]` is the size of the
/// number in place 1, the largest one if it is a range: 0 if it is none, and 1 if it is left out.
///
/// The limits are where the engine takes about a second, or where the result is too large anyway.
const LIMITS: &[(&[&str], usize, &str)] = &[
    (&["FACT"], 0, "IF({0}+0>=171,#NUM!,{0})"),
    (&["FACTDOUBLE"], 0, "IF({0}+0>=301,#NUM!,{0})"),
    // As many ways to choose some as to leave the others out.
    (
        &["COMBIN"],
        1,
        "IF([1]<=1E6,{1},IF([0]-[1]>1E6,#NUM!,[0]-[1]))",
    ),
    (&["COMBINA"], 1, "IF([1]>1E7,#NUM!,{1})"),
    (&["PERMUT"], 0, "IF([0]>1E15,#NUM!,{0})"),
    (&["PERMUT"], 1, "IF([1]>1E6,#NUM!,{1})"),
    (&["MULTINOMIAL"], 0, "IF(IFERROR(SUM({*}),0)>2E7,#NUM!,{0})"),
    (&["BASE"], 2, "IF([2]>32767,#NUM!,{2})"),
    (
        &["BESSELI", "BESSELJ", "BESSELK", "BESSELY"],
        1,
        "IF([1]>1E6,#NUM!,{1})",
    ),
    (&["BETA.INV", "BETAINV"], 1, "IF([1]>1E6,#NUM!,{1})"),
    (&["BETA.INV", "BETAINV"], 2, "IF([2]>1E6,#NUM!,{2})"),
    (&["F.INV", "F.INV.RT", "FINV"], 1, "IF([1]>1E7,#NUM!,{1})"),
    (&["F.INV", "F.INV.RT", "FINV"], 2, "IF([2]>1E7,#NUM!,{2})"),
    (&["T.INV", "T.INV.2T", "TINV"], 1, "IF([1]>1E7,#NUM!,{1})"),
    (&["CONFIDENCE.T"], 2, "IF([2]>1E7,#NUM!,{2})"),
    (&["GAMMA.INV", "GAMMAINV"], 1, "IF([1]>1E10,#NUM!,{1})"),
    (&["HYPGEOM.DIST"], 0, "IF([0]>1E6,#NUM!,{0})"),
    (&["DB", "VDB"], 3, "IF([3]>1E6,#NUM!,{3})"),
    (
        &["VDB", "AMORDEGRC", "AMORLINC", "CUMIPMT", "CUMPRINC"],
        4,
        "IF([4]>1E6,#NUM!,{4})",
    ),
    // The engine fails altogether at a day that no calendar has, and at so many digits.
    (&["DATE", "EDATE"], 1, "IF([1]>1E6,#NUM!,{1})"),
    (&["DATE"], 2, "IF([2]>1E7,#NUM!,{2})"),
    (&["DOLLAR", "FIXED"], 1, "IF([1]>30000,#NUM!,{1})"),
    // Each day is looked for among the holidays.
    (
        &["NETWORKDAYS", "WORKDAY"],
        2,
        "IF([1]*ROWS({2})*COLUMNS({2})>1E9,#NULL!,{2})",
    ),
    (
        &["NETWORKDAYS.INTL", "WORKDAY.INTL"],
        3,
        "IF([1]*ROWS({3})*COLUMNS({3})>1E9,#NULL!,{3})",
    ),
    (&["EXPAND"], 1, "IF([1]*[2]>1E6,#NULL!,{1})"),
    (&["WRAPROWS", "WRAPCOLS"], 1, "IF([1]>1E6,#NULL!,{1})"),
    // How often it is replaced times how long it is.
    (
        &["SUBSTITUTE"],
        2,
        "IF((LEN({0})-LEN(SUBSTITUTE({0},{1},\"\")))*LEN({2})>1E6*LEN({1}),#NULL!,{2})",
    ),
    (
        &["REGEXREPLACE"],
        2,
        "IF((MAX(IFERROR(LEN({0}),0))+1)*MAX(IFERROR(LEN({2}),0))>1E8,#NULL!,{2})",
    ),
];

/// Functions whose text can be longer than those they get.
const GROWING: &[&str] = &[
    "ARRAYTOTEXT",
    "CONCAT",
    "CONCATENATE",
    "ENCODEURL",
    "REGEXREPLACE",
    "REPLACE",
    "REPLACEB",
    "SUBSTITUTE",
    "TEXT",
    "TEXTJOIN",
    "VALUETOTEXT",
];

/// The longest text that a formula makes, in characters.
const LONGEST_TEXT: f64 = 1e6;

/// Functions that call the LAMBDA in their last place, with how many values. For MAP it is as many
/// as there are before it.
const CALLING: &[(&str, usize)] = &[
    ("BYCOL", 1),
    ("BYROW", 1),
    ("MAKEARRAY", 2),
    ("MAP", 0),
    ("REDUCE", 2),
    ("SCAN", 2),
];

/// How often a LAMBDA can call itself, or others that call others.
const MOST_CALLS: f64 = 2000.;

/// Functions that are done as soon as they have looked at each of their cells. If a book takes too
/// much, those with others are left out first.
const LIGHT: &[&str] = &[
    "ABS",
    "AND",
    "AVERAGE",
    "AVERAGEA",
    "AVERAGEIF",
    "AVERAGEIFS",
    "CEILING",
    "CEILING.MATH",
    "CHOOSE",
    "COLUMN",
    "COLUMNS",
    "CONCAT",
    "CONCATENATE",
    "COUNT",
    "COUNTA",
    "COUNTBLANK",
    "COUNTIF",
    "COUNTIFS",
    "DATE",
    "DATEDIF",
    "DATEVALUE",
    "DAY",
    "DAYS",
    "DAYS360",
    "EDATE",
    "EOMONTH",
    "EVEN",
    "EXACT",
    "EXP",
    "FALSE",
    "FIND",
    "FIXED",
    "FLOOR",
    "FLOOR.MATH",
    "HLOOKUP",
    "HOUR",
    "IF",
    "IFERROR",
    "IFNA",
    "IFS",
    "INDEX",
    "INT",
    "ISBLANK",
    "ISERR",
    "ISERROR",
    "ISEVEN",
    "ISLOGICAL",
    "ISNA",
    "ISNONTEXT",
    "ISNUMBER",
    "ISODD",
    "ISTEXT",
    "LARGE",
    "LEFT",
    "LEN",
    "LN",
    "LOG",
    "LOG10",
    "LOOKUP",
    "LOWER",
    "MATCH",
    "MAX",
    "MAXIFS",
    "MEDIAN",
    "MID",
    "MIN",
    "MINIFS",
    "MINUTE",
    "MOD",
    "MONTH",
    "MROUND",
    "N",
    "NA",
    "NOT",
    "NOW",
    "ODD",
    "OR",
    "PI",
    "POWER",
    "PRODUCT",
    "PROPER",
    "QUOTIENT",
    "RADIANS",
    "RANK",
    "RANK.EQ",
    "REPT",
    "RIGHT",
    "ROUND",
    "ROUNDDOWN",
    "ROUNDUP",
    "ROW",
    "ROWS",
    "SEARCH",
    "SIGN",
    "SMALL",
    "SQRT",
    "STDEV",
    "STDEV.P",
    "STDEV.S",
    "SUBTOTAL",
    "SUM",
    "SUMIF",
    "SUMIFS",
    "SUMPRODUCT",
    "SUMSQ",
    "SWITCH",
    "T",
    "TEXT",
    "TEXTJOIN",
    "TIME",
    "TODAY",
    "TRIM",
    "TRUE",
    "TRUNC",
    "UPPER",
    "VALUE",
    "VLOOKUP",
    "WEEKDAY",
    "WEEKNUM",
    "XLOOKUP",
    "XOR",
    "YEAR",
    "YEARFRAC",
];

/// Reads a formula that is written here.
pub(super) fn read(formula: &str) -> Node {
    let mut parser = new_parser_english(vec!["T".to_owned()], Vec::new(), HashMap::new());
    let cell = CellReferenceRC {
        sheet: "T".to_owned(),
        row: 1,
        column: 1,
    };
    parser.parse(formula, &cell)
}

/// [`LIMITS`] by function, as the engine reads them. A value is a text in them, `{1}`.
static READ_LIMITS: LazyLock<HashMap<&str, Vec<(usize, Node)>>> = LazyLock::new(|| {
    let mut out: HashMap<&str, Vec<(usize, Node)>> = HashMap::new();
    for (names, place, limit) in LIMITS {
        let limit = (0..5).fold((*limit).to_owned(), |limit, ix| {
            let size = format!("MAX(IFERROR(ABS({{{ix}}}+0),0))");
            limit.replace(&format!("[{ix}]"), &size)
        });
        let limit = read(&limit.replace('{', "\"{").replace('}', "}\""));
        for name in *names {
            let limits = out.entry(name).or_default();
            limits.push((*place, limit.clone()));
        }
    }
    out
});

static LIGHT_SET: LazyLock<HashSet<&str>> = LazyLock::new(|| LIGHT.iter().copied().collect());

/// Parts of a formula to build others from.
static LET: LazyLock<Node> = LazyLock::new(|| read("LET(x,\"{0}\",\"{1}\")"));
static SHORT_ENOUGH: LazyLock<Node> =
    LazyLock::new(|| read("IF(LEN(\"{0}\")>\"{1}\",#NULL!,\"{0}\")"));
static NOT_TOO_DEEP: LazyLock<Node> = LazyLock::new(|| read("IF(\"{0}\">\"{1}\",#NULL!,\"{2}\")"));
static DEEPER: LazyLock<Node> = LazyLock::new(|| read("\"{0}\"+1"));

/// Reads what is written here, and has the engine read what it needs for that.
pub(super) fn prepare() {
    LazyLock::force(&READ_LIMITS);
    LazyLock::force(&LIGHT_SET);
    for part in [&LET, &SHORT_ENOUGH, &NOT_TOO_DEEP, &DEEPER] {
        LazyLock::force(part);
    }
}

/// Has the formulas of a model come to what Excel makes of them, and puts limits in them. With
/// `only_light`, those that can take much time are left out. Returns whether that was any.
///
/// What is in the other cells has to be in the model before.
pub(super) fn guard(model: &mut Model<'_>, only_light: bool) -> Result<bool, String> {
    let mut left_out = false;
    let cells = Cells::new(&model.workbook, truths(model));
    let formulas = model.parsed_formulas.iter_mut().flatten();
    for (formula, _) in formulas {
        if only_light && !is_light(formula) {
            *formula = Arc::new(TOO_MUCH);
            left_out = true;
            continue;
        }
        let mut next = Node::clone(formula);
        as_excel(&mut next, &cells);
        if needs_limits(&next) {
            Limiter::default().limit(&mut next, None, false);
        }
        *formula = Arc::new(next);
    }
    cells.copies().put_in(model)?;
    Ok(left_out)
}

/// The parts that a part of a formula is made of.
pub(super) fn parts(node: &Node) -> Vec<&Node> {
    match node {
        Node::OpRangeKind { left, right }
        | Node::OpConcatenateKind { left, right }
        | Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right }
        | Node::CompareKind { left, right, .. } => vec![left, right],
        Node::FunctionKind { args, .. } | Node::NamedFunctionKind { args, .. } => {
            args.iter().collect()
        }
        Node::LambdaDefKind { body, .. } => vec![body],
        Node::LambdaCallKind { lambda, args } => {
            std::iter::once(&**lambda).chain(args.iter()).collect()
        }
        Node::ImplicitIntersection { child, .. } | Node::SpillRangeOperator { child } => {
            vec![child]
        }
        Node::UnaryKind { right, .. } => vec![right],
        _ => Vec::new(),
    }
}

/// As [`parts`], to change them.
pub(super) fn parts_mut(node: &mut Node) -> Vec<&mut Node> {
    match node {
        Node::OpRangeKind { left, right }
        | Node::OpConcatenateKind { left, right }
        | Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right }
        | Node::CompareKind { left, right, .. } => vec![left, right],
        Node::FunctionKind { args, .. } | Node::NamedFunctionKind { args, .. } => {
            args.iter_mut().collect()
        }
        Node::LambdaDefKind { body, .. } => vec![body],
        Node::LambdaCallKind { lambda, args } => std::iter::once(&mut **lambda)
            .chain(args.iter_mut())
            .collect(),
        Node::ImplicitIntersection { child, .. } | Node::SpillRangeOperator { child } => {
            vec![child]
        }
        Node::UnaryKind { right, .. } => vec![right],
        _ => Vec::new(),
    }
}

/// What the function is called that a part of a formula is. Empty if it is none.
pub(super) fn function(node: &Node) -> String {
    match node {
        Node::FunctionKind { kind, .. } => kind.to_localized_name(get_default_language()),
        _ => String::new(),
    }
}

fn is_light(node: &Node) -> bool {
    let is = match node {
        Node::FunctionKind { .. } => LIGHT_SET.contains(function(node).as_str()),
        Node::LambdaDefKind { .. }
        | Node::LambdaCallKind { .. }
        | Node::NamedFunctionKind { .. }
        | Node::OpRangeKind { .. } => false,
        _ => true,
    };
    is && parts(node).into_iter().all(is_light)
}

/// Whether anything in a formula has a limit.
fn needs_limits(node: &Node) -> bool {
    let is = match node {
        Node::FunctionKind { .. } => {
            let name = function(node);
            let name = name.as_str();
            READ_LIMITS.contains_key(name) || GROWING.contains(&name)
        }
        Node::OpConcatenateKind { .. } | Node::LambdaDefKind { .. } => true,
        _ => false,
    };
    is || parts(node).into_iter().any(needs_limits)
}

/// How many parts of a text that is joined are not written in the formula.
fn joined_values(node: &Node) -> usize {
    match node {
        Node::OpConcatenateKind { left, right } => joined_values(left) + joined_values(right),
        Node::StringKind(_) | Node::NumberKind(_) | Node::BooleanKind(_) => 0,
        _ => 1,
    }
}

/// Whether a part can be written more than once without being worked out more than once.
fn is_simple(node: &Node) -> bool {
    matches!(
        node,
        Node::BooleanKind(_)
            | Node::NumberKind(_)
            | Node::StringKind(_)
            | Node::ReferenceKind { .. }
            | Node::RangeKind { .. }
            | Node::NamedVariableKind { .. }
            | Node::ErrorKind(_)
            | Node::EmptyArgKind
    )
}

/// `{1}` in what is written here.
fn place_of(node: &Node) -> Option<&str> {
    match node {
        Node::StringKind(text) => text.strip_prefix('{')?.strip_suffix('}'),
        _ => None,
    }
}

/// Puts `values` in the places for them.
fn fill(node: &mut Node, values: &[Node]) {
    if let Some(place) = place_of(node) {
        let value = place.parse().ok().and_then(|ix: usize| values.get(ix));
        *node = value.cloned().unwrap_or(Node::NumberKind(1.));
        return;
    }
    if let Node::FunctionKind { args, .. } = node
        && args.first().and_then(place_of) == Some("*")
    {
        *args = values.to_vec();
        return;
    }
    for part in parts_mut(node) {
        fill(part, values);
    }
}

pub(super) fn filled(pattern: &Node, values: &[Node]) -> Node {
    let mut out = pattern.clone();
    fill(&mut out, values);
    out
}

/// Puts the limits in one formula.
#[derive(Default)]
struct Limiter {
    names: usize,
}

impl Limiter {
    /// A name that is in no other formula.
    fn name(&mut self) -> String {
        self.names += 1;
        format!("_slide_{}_", self.names)
    }

    /// Goes through a part of a formula. `depth` is the name of the number that says how many calls
    /// deep it is, if it is in a LAMBDA that has one. `joined` says that it is a part of a longer
    /// text, whose length counts.
    fn limit(&mut self, node: &mut Node, depth: Option<&str>, joined: bool) {
        match node {
            Node::LambdaDefKind { parameters, body } => {
                // It can be called from anywhere, by itself too: it is told how deep that is.
                let name = self.name();
                self.limit(body, Some(&name), false);
                let depth = variable(&name);
                let inside = std::mem::replace(&mut **body, Node::EmptyArgKind);
                **body = filled(
                    &NOT_TOO_DEEP,
                    &[depth, Node::NumberKind(MOST_CALLS), inside],
                );
                parameters.splice(0..0, new_parameters(&[name]));
            }
            Node::NamedFunctionKind { args, .. } => {
                for arg in &mut *args {
                    self.limit(arg, depth, false);
                }
                args.insert(0, deeper(depth));
            }
            Node::LambdaCallKind { lambda, args } => {
                for arg in &mut *args {
                    self.limit(arg, depth, false);
                }
                // One that is called where it stands is called by nothing else.
                if let Node::LambdaDefKind { body, .. } = &mut **lambda {
                    self.limit(body, depth, false);
                } else {
                    self.limit(lambda, depth, false);
                    args.insert(0, deeper(depth));
                }
            }
            Node::OpConcatenateKind { left, right } => {
                self.limit(left, depth, true);
                self.limit(right, depth, true);
                // With one value it gets longer only by what is written beside it.
                if !joined && joined_values(node) > 1 {
                    self.keep_short(node);
                }
            }
            Node::FunctionKind { .. } => self.limit_function(node, depth),
            _ => {
                for part in parts_mut(node) {
                    self.limit(part, depth, false);
                }
            }
        }
    }

    fn limit_function(&mut self, node: &mut Node, depth: Option<&str>) {
        let name = function(node);
        let Node::FunctionKind { args, .. } = node else {
            return;
        };
        let calling = CALLING.iter().find(|(held, _)| *held == name);
        if let (Some((_, values)), Some((last, before))) = (calling, args.split_last_mut()) {
            let values = if *values == 0 { before.len() } else { *values };
            for arg in before {
                self.limit(arg, depth, false);
            }
            if let Node::LambdaDefKind { body, .. } = last {
                self.limit(body, depth, false);
            } else {
                self.limit(last, depth, false);
                self.call_with_depth(last, values, depth);
            }
            return;
        }
        for arg in &mut *args {
            self.limit(arg, depth, false);
        }
        // Where only one of them is replaced, the text does not grow by more than that.
        let one_only = name == "SUBSTITUTE" && args.len() > 3;
        if let Some(limits) = READ_LIMITS.get(name.as_str()).filter(|_| !one_only) {
            // With values that are worked out once.
            let mut named = Vec::new();
            for arg in args.iter_mut().filter(|arg| !is_simple(arg)) {
                let name = self.name();
                let value = std::mem::replace(arg, variable(&name));
                named.push((name, value));
            }
            let values = args.clone();
            for (place, limit) in limits {
                if let Some(arg) = args.get_mut(*place) {
                    *arg = filled(limit, &values);
                }
            }
            for (name, value) in named.into_iter().rev() {
                let_be(node, name, value);
            }
        }
        if GROWING.contains(&name.as_str()) {
            self.keep_short(node);
        }
    }

    /// `last` is a LAMBDA by a name or from a formula, which a function calls with some `values`: it
    /// gets how deep it is before them.
    fn call_with_depth(&mut self, last: &mut Node, values: usize, depth: Option<&str>) {
        let names: Vec<String> = (0..values).map(|_| self.name()).collect();
        let given = names.iter().map(|name| variable(name));
        let args = std::iter::once(deeper(depth)).chain(given).collect();
        let lambda = std::mem::replace(last, Node::EmptyArgKind);
        *last = Node::LambdaDefKind {
            parameters: new_parameters(&names),
            body: Box::new(Node::LambdaCallKind {
                lambda: Box::new(lambda),
                args,
            }),
        };
    }

    /// Has a part that makes a text come to an error if that is too long.
    fn keep_short(&mut self, node: &mut Node) {
        let name = self.name();
        let values = [variable(&name), Node::NumberKind(LONGEST_TEXT)];
        let value = std::mem::replace(node, filled(&SHORT_ENOUGH, &values));
        let_be(node, name, value);
    }
}

/// Has `name` be `value` in a part of a formula.
pub(super) fn let_be(node: &mut Node, name: String, value: Node) {
    let inside = std::mem::replace(node, LET.clone());
    if let Node::FunctionKind { args, .. } = node {
        *args = vec![variable(&name), value, inside];
    }
}

pub(super) fn variable(name: &str) -> Node {
    Node::NamedVariableKind {
        name: name.to_owned(),
        id: None,
    }
}

/// Those of a LAMBDA. Only the engine can make them.
fn new_parameters(names: &[String]) -> Vec<NamedVariable> {
    match read(&format!("LAMBDA({},1)", names.join(","))) {
        Node::LambdaDefKind { parameters, .. } => parameters,
        _ => Vec::new(),
    }
}

/// How deep a call from here is.
fn deeper(depth: Option<&str>) -> Node {
    depth.map_or(Node::NumberKind(1.), |name| {
        filled(&DEEPER, &[variable(name)])
    })
}
