//! Advance expressions (M13 13.5a, ADR-0280): the grammar, type checking, exact evaluation and limits.

use std::collections::BTreeMap;

use concordia_assets::Parameter;
use concordia_assets::anim_graph_expr::{
    EvalError, Expr, ExprError, ExprErrorKind, MAX_CHARS, MAX_DEPTH, Node, NodeKind, ParamValues,
    UnaryOp,
};
use proptest::prelude::*;

/// The expression as a fully parenthesized s-expression, to read precedence and associativity.
fn sexpr(node: &Node) -> String {
    match &node.kind {
        NodeKind::Bool(b) => b.to_string(),
        NodeKind::Int(i) => i.to_string(),
        NodeKind::Float(f) => format!("{f:?}"),
        NodeKind::Param(name) => name.clone(),
        NodeKind::Unary { op, operand } => {
            let op = match op {
                UnaryOp::Neg => "-",
                UnaryOp::Not => "!",
            };
            format!("({op} {})", sexpr(operand))
        }
        NodeKind::Binary { op, lhs, rhs } => {
            format!("({} {} {})", op.symbol(), sexpr(lhs), sexpr(rhs))
        }
    }
}

fn parsed(src: &str) -> String {
    sexpr(
        Expr::parse(src)
            .unwrap_or_else(|e| panic!("{src:?}: {e}"))
            .root(),
    )
}

fn parse_err(src: &str) -> ExprError {
    match Expr::parse(src) {
        Ok(e) => panic!("{src:?} parsed as {}", sexpr(e.root())),
        Err(e) => e,
    }
}

fn params() -> BTreeMap<String, Parameter> {
    [
        ("speed", Parameter::Float(0.0)),
        ("blend", Parameter::Float(0.0)),
        ("count", Parameter::Int(0)),
        ("zero", Parameter::Int(0)),
        ("big", Parameter::Int(0)),
        ("grounded", Parameter::Bool(false)),
        ("jump", Parameter::Trigger),
    ]
    .into_iter()
    .map(|(n, p)| (n.to_owned(), p))
    .collect()
}

fn check_err(src: &str) -> ExprError {
    let expr = Expr::parse(src).unwrap_or_else(|e| panic!("{src:?}: {e}"));
    match expr.check(&params()) {
        Ok(_) => panic!("{src:?} type-checked"),
        Err(e) => e,
    }
}

/// Parameter values for evaluation.
#[derive(Debug, Default)]
struct Values {
    floats: BTreeMap<String, f32>,
    ints: BTreeMap<String, i32>,
    bools: BTreeMap<String, bool>,
    fired: Vec<String>,
}

impl ParamValues for Values {
    fn float(&self, name: &str) -> Option<f32> {
        self.floats.get(name).copied()
    }
    fn int(&self, name: &str) -> Option<i32> {
        self.ints.get(name).copied()
    }
    fn bool(&self, name: &str) -> Option<bool> {
        self.bools.get(name).copied()
    }
    fn fired(&self, name: &str) -> bool {
        self.fired.iter().any(|f| f == name)
    }
}

fn values() -> Values {
    let mut v = Values::default();
    v.floats.insert("speed".into(), 2.5);
    v.floats.insert("blend".into(), 0.25);
    v.ints.insert("count".into(), 7);
    v.ints.insert("zero".into(), 0);
    v.ints.insert("big".into(), i32::MAX);
    v.bools.insert("grounded".into(), true);
    v
}

fn eval_with(src: &str, v: &Values) -> Result<bool, EvalError> {
    let expr = Expr::parse(src).unwrap_or_else(|e| panic!("{src:?}: {e}"));
    let checked = expr
        .check(&params())
        .unwrap_or_else(|e| panic!("{src:?}: {e}"));
    checked.eval(v)
}

fn eval(src: &str) -> Result<bool, EvalError> {
    eval_with(src, &values())
}

#[test]
fn expressions_parse_the_adr_0280_grammar() {
    // Precedence: unary > * / > + - > relational > equality > && > ||.
    assert_eq!(parsed("1 + 2 * 3"), "(+ 1 (* 2 3))");
    assert_eq!(parsed("1 * 2 + 3"), "(+ (* 1 2) 3)");
    assert_eq!(parsed("-a * b"), "(* (- a) b)");
    assert_eq!(parsed("!a && b"), "(&& (! a) b)");
    assert_eq!(parsed("a + 1 < b * 2"), "(< (+ a 1) (* b 2))");
    assert_eq!(parsed("a < b == c > d"), "(== (< a b) (> c d))");
    assert_eq!(parsed("a == b && c != d"), "(&& (== a b) (!= c d))");
    assert_eq!(parsed("a || b && c"), "(|| a (&& b c))");
    assert_eq!(parsed("a && b || c"), "(|| (&& a b) c)");
    // Associativity: binary operators are left-associative; comparisons don't chain.
    assert_eq!(parsed("a - b - c"), "(- (- a b) c)");
    assert_eq!(parsed("a / b / c"), "(/ (/ a b) c)");
    assert_eq!(parsed("a || b || c"), "(|| (|| a b) c)");
    assert_eq!(parsed("--a"), "(- (- a))");
    assert_eq!(parsed("!!a"), "(! (! a))");
    for (src, column) in [
        ("a < b < c", 7),
        ("a == b != c", 8),
        ("(a < b < c)", 8),
        ("(a == b == c)", 9),
    ] {
        let e = parse_err(src);
        assert_eq!(
            (e.kind, e.column),
            (ExprErrorKind::Syntax, column),
            "{src:?}: {e}"
        );
        assert!(e.message.contains("don't chain"), "{src:?}: {e}");
    }
    // Parentheses group and add no node.
    assert_eq!(parsed("(1 + 2) * 3"), "(* (+ 1 2) 3)");
    assert_eq!(parsed("a - (b - c)"), "(- a (- b c))");
    assert_eq!(parsed("((a))"), "a");
    // Literals: bools, ints, floats (decimal and exponent forms); whitespace is free.
    assert_eq!(parsed("true||false"), "(|| true false)");
    assert_eq!(parsed("2147483647"), "2147483647");
    assert_eq!(
        parsed("1.5 + 1. + 2e3 + 2.5E-1"),
        "(+ (+ (+ 1.5 1.0) 2000.0) 0.25)"
    );
    assert_eq!(parsed(" \tspeed_2\n>0 "), "(> speed_2 0)");
    // Full trees with their columns (1-based, in chars; a binary node's column is its operator's).
    let shapes: Vec<(&str, Node)> = ["speed > 0.5 && !grounded", "-(count + 1) * 2 == 3.5"]
        .into_iter()
        .map(|src| (src, Expr::parse(src).unwrap().root().clone()))
        .collect();
    insta::assert_debug_snapshot!(shapes);
}

#[test]
fn expressions_are_type_checked() {
    // Well-typed: triggers are bool, int op float promotes, bools compare with == and !=.
    let p = params();
    for ok in [
        "jump && grounded",
        "count * 0.5 > speed",
        "grounded == !jump",
        "-count < 3 || blend >= 1e-3",
        "count / 2 != 3",
    ] {
        Expr::parse(ok)
            .unwrap()
            .check(&p)
            .unwrap_or_else(|e| panic!("{ok:?}: {e}"));
    }

    // An unknown parameter names the nearest one.
    let e = check_err("speeed > 1.0");
    assert_eq!((e.kind, e.column), (ExprErrorKind::UnknownParameter, 1));
    assert!(e.message.contains("did you mean `speed`"), "{}", e.message);
    let e = check_err("grounded && nothing_like_it");
    assert_eq!((e.kind, e.column), (ExprErrorKind::UnknownParameter, 13));

    // Bool/number mismatches point at the operator.
    let e = check_err("grounded + 1 > 0");
    assert_eq!((e.kind, e.column), (ExprErrorKind::Type, 10));
    let e = check_err("grounded == 1");
    assert_eq!((e.kind, e.column), (ExprErrorKind::Type, 10));
    let e = check_err("count && grounded");
    assert_eq!((e.kind, e.column), (ExprErrorKind::Type, 7));
    let e = check_err("!speed");
    assert_eq!((e.kind, e.column), (ExprErrorKind::Type, 1));
    let e = check_err("-jump");
    assert_eq!((e.kind, e.column), (ExprErrorKind::Type, 1));
    let e = check_err("grounded < jump");
    assert_eq!((e.kind, e.column), (ExprErrorKind::Type, 10));

    // The result must be bool.
    let e = check_err("speed * 2");
    assert_eq!((e.kind, e.column), (ExprErrorKind::Type, 1));
    assert!(e.message.contains("bool"), "{}", e.message);

    // Syntax errors carry their column (the end of input is one past the last char).
    let cases = [
        ("speed >", 8),
        ("speed > 1.0 )", 13),
        ("(speed > 1.0", 13),
        ("", 1),
        ("speed = 1", 7),
        ("speed & grounded", 7),
        ("speed | grounded", 7),
        ("abs(speed) > 1", 4),
        ("pose.speed > 1", 5),
        ("name == \"run\"", 9),
        ("inf > speed", 1),
        ("speed < NaN", 9),
        ("1e39 > speed", 1),
        ("2147483648 > count", 1),
        ("1e > speed", 1),
        ("speed > 1 2", 11),
        ("é > 1", 1),
        ("speed % 2 > 1", 7),
    ];
    for (src, column) in cases {
        let e = parse_err(src);
        assert_eq!(
            (e.kind, e.column),
            (ExprErrorKind::Syntax, column),
            "{src:?}: {e}"
        );
        assert!(!e.message.is_empty());
    }
    assert!(parse_err("speed = 1").message.contains("=="));
    assert!(parse_err("abs(speed) > 1").message.contains("call"));
}

#[test]
fn expression_evaluation_is_exact_and_deterministic() {
    // int/int truncates toward zero.
    assert_eq!(eval("7 / 2 == 3"), Ok(true));
    assert_eq!(eval("-7 / 2 == -3"), Ok(true));
    assert_eq!(eval("count / 2 == 3"), Ok(true));
    assert_eq!(eval("1 / 2 == 0"), Ok(true));
    // int arithmetic wraps (i32).
    assert_eq!(eval("big + 1 == -2147483647 - 1"), Ok(true));
    assert_eq!(eval("big * 2 == -2"), Ok(true));
    assert_eq!(eval("-(-2147483647 - 1) < 0"), Ok(true));
    assert_eq!(eval("(-2147483647 - 1) / -1 < 0"), Ok(true));
    // mixed int/float promotes to f32.
    assert_eq!(eval("1 / 2.0 == 0.5"), Ok(true));
    assert_eq!(eval("count + 0.5 == 7.5"), Ok(true));
    assert_eq!(eval("16777217 == 16777216.0"), Ok(true));
    // floats are f32 (in f64, 0.1 + 0.2 != 0.3).
    assert_eq!(eval("0.1 + 0.2 == 0.3"), Ok(true));
    assert_eq!(eval("speed * blend == 0.625"), Ok(true));
    // float division by zero is IEEE.
    assert_eq!(eval("1.0 / 0.0 > 3.4e38"), Ok(true));
    assert_eq!(eval("0.0 / 0.0 == 0.0 / 0.0"), Ok(false));
    // int division by zero is an error at the operator's column.
    assert_eq!(
        eval("count / zero > 0"),
        Err(EvalError::DivisionByZero { column: 7 })
    );
    assert_eq!(
        eval("1 / (count - 7) > 0"),
        Err(EvalError::DivisionByZero { column: 3 })
    );
    // && and || short-circuit.
    assert_eq!(eval("false && count / zero > 0"), Ok(false));
    assert_eq!(eval("true || count / zero > 0"), Ok(true));
    assert_eq!(
        eval("grounded && !(count / zero > 0)"),
        Err(EvalError::DivisionByZero { column: 21 })
    );
    // Bools, triggers ("fired this tick") and equality on bools.
    assert_eq!(eval("grounded == true"), Ok(true));
    assert_eq!(eval("jump"), Ok(false));
    let mut fired = values();
    fired.fired.push("jump".into());
    assert_eq!(eval_with("jump && grounded", &fired), Ok(true));
    assert_eq!(eval_with("jump != grounded", &fired), Ok(false));
    // Comparisons.
    assert_eq!(
        eval("speed >= 2.5 && speed <= 2.5 && speed > 2 && count < 8"),
        Ok(true)
    );
    // A parameter without a value is an error, not a default.
    let mut missing = values();
    missing.floats.remove("speed");
    assert_eq!(
        eval_with("count > 0 && speed > 1.0", &missing),
        Err(EvalError::MissingParameter { column: 14 })
    );
    // The same expression and values give the same answer every time.
    let expr = Expr::parse("speed * 3.3 / blend - count > 1e-3 || jump")
        .unwrap()
        .check(&params())
        .unwrap();
    let v = values();
    let first = expr.eval(&v);
    for _ in 0..100 {
        assert_eq!(expr.eval(&v), first);
    }
}

#[test]
fn expressions_reject_over_long_or_deep_input() {
    // Length counts chars, not bytes.
    let longest = format!("true{}", " ".repeat(MAX_CHARS - 4));
    assert!(Expr::parse(&longest).is_ok());
    let e = parse_err(&format!("{longest} "));
    assert_eq!((e.kind, e.column), (ExprErrorKind::TooLong, MAX_CHARS + 1));
    let wide = format!("true{}", "\u{a0}".repeat(MAX_CHARS - 4));
    assert!(
        Expr::parse(&wide).is_ok(),
        "non-breaking spaces count as one char each"
    );

    // Depth is the height of the tree: a leaf is 1, each operator adds 1, parentheses add none.
    let deepest = format!("{}true", "!".repeat(MAX_DEPTH - 1));
    assert!(Expr::parse(&deepest).is_ok());
    let e = parse_err(&format!("!{deepest}"));
    assert_eq!(e.kind, ExprErrorKind::TooDeep);
    assert!((1..=MAX_DEPTH + 1).contains(&e.column), "{e}");
    let chain = |n: usize| vec!["true"; n].join("||");
    assert!(Expr::parse(&chain(MAX_DEPTH)).is_ok());
    assert_eq!(
        parse_err(&chain(MAX_DEPTH + 1)).kind,
        ExprErrorKind::TooDeep
    );
    let parens = format!("{}true{}", "(".repeat(100), ")".repeat(100));
    assert!(Expr::parse(&parens).is_ok(), "parentheses add no depth");
    let nested = format!("{}1{}", "(1+".repeat(MAX_DEPTH), ")".repeat(MAX_DEPTH));
    assert_eq!(
        parse_err(&format!("{nested} > 0")).kind,
        ExprErrorKind::TooDeep
    );
}

/// The static types the generator builds.
#[derive(Clone, Copy)]
enum Ty {
    Bool,
    Int,
    Float,
}

const LOGIC: [&str; 4] = ["&&", "||", "==", "!="];
const COMPARE: [&str; 6] = ["<", "<=", ">", ">=", "==", "!="];
const ARITH: [&str; 4] = ["+", "-", "*", "/"];

fn op(ops: &'static [&'static str]) -> impl Strategy<Value = &'static str> {
    prop::sample::select(ops)
}

fn binary(
    a: BoxedStrategy<String>,
    ops: &'static [&'static str],
    b: BoxedStrategy<String>,
) -> BoxedStrategy<String> {
    (a, op(ops), b)
        .prop_map(|(a, op, b)| format!("({a} {op} {b})"))
        .boxed()
}

/// A literal or parameter of a type.
fn leaf(ty: Ty) -> BoxedStrategy<String> {
    match ty {
        Ty::Bool => prop::sample::select(vec!["true", "false", "grounded", "jump"])
            .prop_map(str::to_owned)
            .boxed(),
        Ty::Int => prop_oneof![
            any::<i32>().prop_map(|i| match i {
                i32::MIN => "(-2147483647 - 1)".to_owned(),
                i if i < 0 => format!("({i})"),
                i => i.to_string(),
            }),
            prop::sample::select(vec!["count", "zero", "big"]).prop_map(str::to_owned),
        ]
        .boxed(),
        Ty::Float => prop_oneof![
            any::<f32>()
                .prop_filter("finite", |f| f.is_finite())
                .prop_map(|f| if f < 0.0 {
                    format!("({f:?})")
                } else {
                    format!("{f:?}")
                }),
            prop::sample::select(vec!["speed", "blend"]).prop_map(str::to_owned),
        ]
        .boxed(),
    }
}

/// A well-typed expression's source, of type `ty`, at most `depth` operators deep.
fn expr_of(ty: Ty, depth: u32) -> BoxedStrategy<String> {
    if depth == 0 {
        return leaf(ty);
    }
    let sub = move |t| expr_of(t, depth - 1);
    let num = move || prop_oneof![sub(Ty::Int), sub(Ty::Float)].boxed();
    match ty {
        Ty::Bool => prop_oneof![
            leaf(ty),
            binary(sub(Ty::Bool), &LOGIC, sub(Ty::Bool)),
            binary(num(), &COMPARE, num()),
            sub(Ty::Bool).prop_map(|a| format!("!{a}")),
        ]
        .boxed(),
        Ty::Int => prop_oneof![
            leaf(ty),
            binary(sub(Ty::Int), &ARITH, sub(Ty::Int)),
            sub(Ty::Int).prop_map(|a| format!("-{a}")),
        ]
        .boxed(),
        Ty::Float => prop_oneof![
            leaf(ty),
            binary(sub(Ty::Float), &ARITH, num()),
            binary(sub(Ty::Int), &ARITH, sub(Ty::Float)),
            sub(Ty::Float).prop_map(|a| format!("-{a}")),
        ]
        .boxed(),
    }
}

fn any_values() -> impl Strategy<Value = Values> {
    (
        any::<f32>(),
        any::<f32>(),
        any::<i32>(),
        any::<i32>(),
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(|(speed, blend, count, big, grounded, jump)| {
            let mut v = Values::default();
            v.floats.insert("speed".into(), speed);
            v.floats.insert("blend".into(), blend);
            v.ints.insert("count".into(), count);
            v.ints.insert("zero".into(), 0);
            v.ints.insert("big".into(), big);
            v.bools.insert("grounded".into(), grounded);
            if jump {
                v.fired.push("jump".into());
            }
            v
        })
}

proptest! {
    #[test]
    fn well_typed_expressions_never_panic_and_evaluate_the_same_twice(
        src in expr_of(Ty::Bool, 4),
        v in any_values(),
    ) {
        let expr = match Expr::parse(&src) {
            Ok(expr) => expr,
            Err(e) if matches!(e.kind, ExprErrorKind::TooLong | ExprErrorKind::TooDeep) => {
                return Ok(());
            }
            Err(e) => panic!("{src:?}: {e}"),
        };
        let checked = expr.check(&params()).unwrap_or_else(|e| panic!("{src:?}: {e}"));
        let first = checked.eval(&v);
        prop_assert_eq!(checked.eval(&v), first);
        if let Err(e) = first {
            prop_assert!(matches!(e, EvalError::DivisionByZero { .. }), "{src:?}: {e:?}");
        }
    }
}
