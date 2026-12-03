# ADR-0280: Advance expressions in animation graphs
- Status: Accepted (M13 done, 2026-12-03; decisions approved by the author in the refinement; written in full by step 13.5a, wired by 13.5b)
- Date: 2026-12-03
- Builds on: ADR-0017 (M13), ADR-0063 (determinism), ADR-0074 (animation runtime)

## Context
Godot's `AnimationNodeStateMachineTransition.advance_expression` runs a GDScript `Expression` against a node's properties. A Concordia graph has only its typed parameters, and agents must be able to read and check every condition at import.

## Decision
1. **A small typed language** over the graph's parameters (below): literals, parameter names, arithmetic, comparisons, logic and parentheses. No calls, members, assignment, strings or constants.
2. **Checked at import:** parse and type errors give a 1-based column. 13.5b adds the node and transition index (`AnimGraphError::Expression { node, index, column, reason }`).
3. **At run time** an expression is evaluated each tick its transition is considered. An int division by zero makes it false for that tick, and `anim.inspect` reports `expression_error`, like a failed Godot `execute`. An `Auto` transition needs both its `condition` and its `expression` (Godot).

### Grammar
Whitespace (any Unicode whitespace) separates tokens and is otherwise ignored.

```ebnf
expr       = or ;
or         = and , { "||" , and } ;
and        = equality , { "&&" , equality } ;
equality   = relational , [ ( "==" | "!=" ) , relational ] ;      (* doesn't chain *)
relational = additive , [ ( "<" | "<=" | ">" | ">=" ) , additive ] ; (* doesn't chain *)
additive   = term , { ( "+" | "-" ) , term } ;
term       = unary , { ( "*" | "/" ) , unary } ;
unary      = ( "-" | "!" ) , unary | primary ;
primary    = "true" | "false" | int | float | name | "(" , expr , ")" ;
name       = ( letter | "_" ) , { letter | digit | "_" } ;         (* not followed by "(" *)
int        = digit , { digit } ;                                  (* 0 ..= 2147483647 *)
float      = digit , { digit } , "." , { digit } , [ exponent ]
           | digit , { digit } , exponent ;                       (* finite as f32 *)
exponent   = ( "e" | "E" ) , [ "+" | "-" ] , digit , { digit } ;
letter     = "A" .. "Z" | "a" .. "z" ;
digit      = "0" .. "9" ;
```

**Precedence and associativity**, loosest first:

| Level | Operators | Associativity |
|---|---|---|
| 1 | `\|\|` | left |
| 2 | `&&` | left |
| 3 | `==` `!=` | none: `a == b != c` is an error |
| 4 | `<` `<=` `>` `>=` | none: `a < b < c` is an error |
| 5 | `+` `-` | left |
| 6 | `*` `/` | left |
| 7 | prefix `-` `!` | right (`--a`, `!!a`) |

Parentheses only group. Godot's `Expression` puts all six comparisons on one level; with chaining refused, the two-level split only differs for `a < b == c < d`, which here compares two bools (in Godot it is a type error).

**Names** are parameter names. Graph parameter names may also contain `-` or start with a digit (`[A-Za-z0-9_-]+`); such a parameter can't be named in an expression (`move-speed` reads as `move - speed`) and must be renamed. `true` and `false` are literals; `nan`, `inf` and `infinity` (any case) are refused as non-finite literals, so they can't name parameters in expressions either.

**Literals.** An int literal is at most `2147483647` (the least i32 is written `-2147483647 - 1`). A float literal is parsed as the nearest f32 and must be finite (`1e39` is an error). `-` before a literal is the unary operator. A number directly followed by a letter, digit or `_` (`12abc`, `1e`) is malformed.

**Limits.** At most 256 chars (Unicode scalar values, not bytes): longer input is `TooLong` at column 257. The tree is at most 32 deep, where a leaf is 1, each operator adds 1, and parentheses add none: deeper input is `TooDeep` at the first node (in pre-order) at depth 33. A chain `a || b || ...` of 33 terms is 33 deep. The limits bound evaluation's recursion and the text agents must read.

### Types
There are three types: bool, int (i32) and float (f32).
- A `Float` parameter is float, an `Int` parameter is int, and `Bool` parameters and `Trigger`s are bool. A trigger reads true on the tick it fired.
- `+ - * /` take two numbers. Int with int is int; any float makes the operation float, and an int operand is converted to the nearest f32 (`16777217` becomes `16777216.0`).
- Unary `-` takes a number and keeps its type. `!`, `&&` and `||` take bools.
- `< <= > >=` take two numbers (promoted as above). `==` and `!=` take two numbers or two bools.
- The whole expression must be bool.

Type errors point at the operator's column (a binary operator's own column, a prefix operator's), and name the offending side. A non-bool result is reported at column 1. An unknown name is reported at its column, with the nearest parameter names (`concordia_core::suggest::did_you_mean`), or the list of parameters.

### Evaluation
- Ints wrap (two's complement) on `+ - *`, negation and `i32::MIN / -1`. Int division truncates toward zero; dividing by int zero is an error.
- Floats follow IEEE 754 single precision with round-to-nearest-even and no fused operations, so results are identical on every platform (ADR-0063). Float division by zero gives ±infinity or NaN, as in Godot; comparisons with NaN are false except `!=`.
- `&&` and `||` short-circuit: `false && 1 / 0 > 0` is false, without error.
- A parameter with no value is an error (the caller supplies defaults).

## Consequences
### As built: the module (13.5a, 2026-12-03)
- `concordia_assets::anim_graph_expr` (`src/anim_graph_expr.rs` and its `lexer`, `parser`, `check` and `eval` submodules). It is a sibling of `anim_graph.rs`, not inside it, because 13.1 changes that file in parallel; 13.5b may re-export it from there.
- `Expr::parse(&str) -> Result<Expr, ExprError>` gives the syntax tree (`Expr::root() -> &Node { column, kind: NodeKind }`; `NodeKind::{Bool, Int, Float, Param, Unary { op: UnaryOp, operand }, Binary { op: BinaryOp, lhs, rhs }}`; `BinaryOp::symbol`).
- `Expr::check(&BTreeMap<String, Parameter>) -> Result<CheckedExpr, ExprError>` applies the type rules and lowers the tree into a `CheckedExpr`: one arena per type (bool, int, float), operands by index, int-to-float promotions made explicit. Evaluation dispatches on statically known types, so it never checks a type at run time.
- `CheckedExpr::eval(&impl ParamValues) -> Result<bool, EvalError>` allocates nothing. `ParamValues` is the player's side: `float`, `int` and `bool` by name (`Option`), and `fired` for triggers.
- `ExprError { column, kind, message }` with `ExprErrorKind::{Syntax, TooLong, TooDeep, UnknownParameter, Type}`; `EvalError::{DivisionByZero { column }, MissingParameter { column }}`. `MAX_CHARS = 256`, `MAX_DEPTH = 32`.
- No existing parser fitted: `concordia-assert`'s language has units, selectors and temporal operators, but no arithmetic or int/float typing, and `concordia-scene`'s lexer reads scene text. Both are separate languages with their own error messages; sharing a lexer would couple them.

13.5b wires it into `StateTransition::expression` and `anim.inspect`.

## Alternatives considered
- **Godot's full `Expression` (GDScript subset):** that is a scripting language, and anything richer belongs in gameplay scripts that set parameters.
- **Conditions only (no expressions):** M5's import would then report every advance expression as unmapped.
- **Evaluating the syntax tree with dynamic values:** simpler, but it re-checks types on every tick and every character; lowering once at import makes the evaluator total over well-typed programs.
- **Chaining comparisons left to right, as Godot does:** `a < b < c` would then compare a bool with a number, a type error with a confusing message; refusing it at parse time says what to write instead.
