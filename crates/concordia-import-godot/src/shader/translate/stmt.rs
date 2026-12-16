//! Mechanical lowering of statements to Slang: declarations (arrays included), control flow, and
//! `discard` as an early return marking the fragment discarded.

use std::fmt::Write;

use super::builtins::Stage;
use super::lower::Lower;
use super::notes::Unsupported;
use super::types::Ty;
use crate::shader::ast::{Expr, ExprKind, Stmt, StmtKind, VarDecl};

impl Lower<'_> {
    /// Lowers `stmts` into `out`, indented `depth` levels.
    pub fn block(
        &mut self,
        stmts: &[Stmt],
        depth: usize,
        out: &mut String,
    ) -> Result<(), Unsupported> {
        self.push_scope();
        let result = stmts.iter().try_for_each(|s| self.stmt(s, depth, out));
        self.pop_scope();
        result
    }

    fn stmt(&mut self, s: &Stmt, depth: usize, out: &mut String) -> Result<(), Unsupported> {
        let pad = "    ".repeat(depth);
        match &s.kind {
            StmtKind::Block(body) => {
                let _ = writeln!(out, "{pad}{{");
                self.block(body, depth + 1, out)?;
                let _ = writeln!(out, "{pad}}}");
            }
            StmtKind::Decl(decls) => {
                for d in decls {
                    let line = self.decl(d)?;
                    let _ = writeln!(out, "{pad}{line};");
                }
            }
            StmtKind::Expr(e) => {
                let code = self.expr(e)?;
                let _ = writeln!(out, "{pad}{};", code.text);
            }
            StmtKind::If(c, then, other) => {
                let c = self.expr(c)?;
                let _ = writeln!(out, "{pad}if ({})", c.text);
                self.body(then, depth, out)?;
                if let Some(other) = other {
                    let _ = writeln!(out, "{pad}else");
                    self.body(other, depth, out)?;
                }
            }
            StmtKind::For {
                init,
                cond,
                step,
                body,
            } => self.for_loop(
                init.as_deref(),
                cond.as_ref(),
                step.as_ref(),
                body,
                depth,
                out,
            )?,
            StmtKind::While(c, body) => {
                let c = self.expr(c)?;
                let _ = writeln!(out, "{pad}while ({})", c.text);
                self.body(body, depth, out)?;
            }
            StmtKind::DoWhile(body, c) => {
                let _ = writeln!(out, "{pad}do");
                self.body(body, depth, out)?;
                let c = self.expr(c)?;
                let _ = writeln!(out, "{pad}while ({});", c.text);
            }
            StmtKind::Switch(subject, cases) => {
                let subject = self.expr(subject)?;
                let _ = writeln!(out, "{pad}switch ({})\n{pad}{{", subject.text);
                for case in cases {
                    match &case.label {
                        Some(l) => {
                            let l = self.expr(l)?;
                            let _ = writeln!(out, "{pad}case {}:", l.text);
                        }
                        None => {
                            let _ = writeln!(out, "{pad}default:");
                        }
                    }
                    let _ = writeln!(out, "{pad}{{");
                    self.block(&case.body, depth + 1, out)?;
                    let _ = writeln!(out, "{pad}}}");
                }
                let _ = writeln!(out, "{pad}}}");
            }
            StmtKind::Break => {
                let _ = writeln!(out, "{pad}break;");
            }
            StmtKind::Continue => {
                let _ = writeln!(out, "{pad}continue;");
            }
            StmtKind::Return(value) => self.ret(value.as_ref(), &pad, out)?,
            StmtKind::Discard => self.discard(s, &pad, out)?,
            StmtKind::Empty => {}
        }
        Ok(())
    }

    /// A body: always braced.
    fn body(&mut self, s: &Stmt, depth: usize, out: &mut String) -> Result<(), Unsupported> {
        let pad = "    ".repeat(depth);
        let _ = writeln!(out, "{pad}{{");
        match &s.kind {
            StmtKind::Block(body) => self.block(body, depth + 1, out)?,
            _ => {
                self.push_scope();
                let r = self.stmt(s, depth + 1, out);
                self.pop_scope();
                r?;
            }
        }
        let _ = writeln!(out, "{pad}}}");
        Ok(())
    }

    fn for_loop(
        &mut self,
        init: Option<&Stmt>,
        cond: Option<&Expr>,
        step: Option<&Expr>,
        body: &Stmt,
        depth: usize,
        out: &mut String,
    ) -> Result<(), Unsupported> {
        let pad = "    ".repeat(depth);
        self.push_scope();
        let result = (|| {
            let init = match init.map(|s| &s.kind) {
                Some(StmtKind::Decl(decls)) => decls
                    .iter()
                    .map(|d| self.decl(d))
                    .collect::<Result<Vec<_>, _>>()?
                    .join(", "),
                Some(StmtKind::Expr(e)) => self.expr(e)?.text,
                _ => String::new(),
            };
            let cond = cond.map(|c| self.expr(c)).transpose()?.map(|c| c.text);
            let step = step.map(|c| self.expr(c)).transpose()?.map(|c| c.text);
            let _ = writeln!(
                out,
                "{pad}for ({init}; {}; {})",
                cond.unwrap_or_default(),
                step.unwrap_or_default()
            );
            self.body(body, depth, out)
        })();
        self.pop_scope();
        result
    }

    /// `type name[n] = init` (no `;`), declaring the local.
    pub(super) fn decl(&mut self, d: &VarDecl) -> Result<String, Unsupported> {
        let len = match &d.ty.array {
            None => None,
            Some(Some(n)) => Some(self.env.values.length(n).ok_or_else(|| {
                Unsupported::new(
                    d.at,
                    "array",
                    format!("`{}`: an array size that isn't constant", d.name),
                )
            })?),
            Some(None) => match d.init.as_ref().map(|e| &e.kind) {
                Some(ExprKind::List(items) | ExprKind::ArrayCtor(_, items)) => Some(items.len()),
                _ => {
                    return Err(Unsupported::new(
                        d.at,
                        "array",
                        format!("`{}`: an array without a size", d.name),
                    ));
                }
            },
        };
        let ty = Ty::of(&d.ty, len);
        let init = match &d.init {
            None => None,
            Some(e) => Some(self.initializer(e)?),
        };
        let name = self.declare(&d.name, ty.clone());
        let constant = if d.constant { "const " } else { "" };
        Ok(match init {
            Some(init) => format!(
                "{constant}{} {name}{} = {init}",
                ty.slang(),
                ty.array_suffix()
            ),
            None => format!(
                "{} {name}{} = {}",
                ty.slang(),
                ty.array_suffix(),
                ty.zero_init()
            ),
        })
    }

    /// An initializer: an expression, or an array's elements as `{...}`.
    fn initializer(&mut self, e: &Expr) -> Result<String, Unsupported> {
        match &e.kind {
            ExprKind::List(items) | ExprKind::ArrayCtor(_, items) => {
                let items = items
                    .iter()
                    .map(|i| self.initializer(i))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(format!("{{{}}}", items.join(", ")))
            }
            _ => Ok(self.expr(e)?.text),
        }
    }

    fn ret(
        &mut self,
        value: Option<&Expr>,
        pad: &str,
        out: &mut String,
    ) -> Result<(), Unsupported> {
        match value {
            Some(v) => {
                let v = self.expr(v)?;
                let text = match (&self.ret, &v.ty) {
                    (Ty::Scalar(_) | Ty::Vector(..), got) if *got != self.ret => {
                        format!("({})({})", self.ret.slang(), v.text)
                    }
                    _ => v.text,
                };
                let _ = writeln!(out, "{pad}return {text};");
            }
            None => {
                let _ = writeln!(out, "{pad}return;");
            }
        }
        Ok(())
    }

    /// `discard` in `fragment()`: the fragment is marked and left.
    fn discard(&mut self, s: &Stmt, pad: &str, out: &mut String) -> Result<(), Unsupported> {
        if !matches!(self.stage, Stage::Fragment | Stage::Canvas) {
            return Err(Unsupported::new(
                s.at,
                "discard",
                "discard outside fragment(); move it into fragment()",
            ));
        }
        self.used.discard = true;
        let _ = writeln!(out, "{pad}{{ gd_f.discarded = true; return; }}");
        Ok(())
    }
}
