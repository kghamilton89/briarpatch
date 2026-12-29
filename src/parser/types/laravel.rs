//! Collect syntax only. Project metadata and competing helper declarations
//! are available once all files have been scanned.
use super::{Collector, Expr, ExprKind, Operand, Receiver, Reference, include_operand, unwrapped};
use crate::symbols::laravel::{Registration, Source};
use php_ast::{ArgKind, MethodCallExpr};

impl Collector<'_> {
    pub(super) fn laravel_include(&mut self, operand: &Expr<'_, '_>, line: u32, column: u32) {
        let ExprKind::FunctionCall(call) = &unwrapped(operand).kind else {
            return;
        };
        let [arg] = &call.args[..] else { return };
        if arg
            .name
            .as_ref()
            .is_some_and(|n| n.parts_slice() != ["path"])
        {
            return;
        }
        let ArgKind::Value(value) = &arg.kind else {
            return;
        };
        let ExprKind::String(text) = &unwrapped(value).kind else {
            return;
        };
        let Some(path) = text.to_str().filter(|s| s.starts_with("routes/")) else {
            return;
        };
        let Reference::Function { names, .. } = self.function_reference(call.name) else {
            return;
        };
        let local = match names.as_slice() {
            [exact] if exact.name.eq_ignore_ascii_case("base_path") => None,
            [local, global] if global.name.eq_ignore_ascii_case("base_path") => {
                Some(local.name.to_ascii_lowercase())
            }
            _ => return,
        };
        self.parsed.routes.push(Registration {
            line,
            column,
            source: Source::BasePath {
                local,
                path: path.into(),
            },
        });
    }

    pub(super) fn laravel_routing(&mut self, call: &MethodCallExpr<'_, '_>) {
        if !identifier(call.method, "withRouting") {
            return;
        }
        let ExprKind::StaticMethodCall(builder) = &unwrapped(call.object).kind else {
            return;
        };
        if !identifier(builder.method, "configure")
            || !matches!(self.receiver(builder.class), Receiver::Named { name }
                if name.eq_ignore_ascii_case(r"Illuminate\Foundation\Application"))
        {
            return;
        }
        // A custom routing closure or an unpack may replace the default routes.
        if call.args.iter().any(|arg| {
            arg.name
                .as_ref()
                .is_none_or(|n| n.parts_slice() == ["using"])
        }) {
            return;
        }
        for arg in call.args.iter() {
            let Some(name) = &arg.name else { continue };
            let kind = match name.parts_slice() {
                ["web"] => "web",
                ["api"] => "api",
                ["commands"] => "commands",
                ["channels"] => "channels",
                _ => continue,
            };
            let ArgKind::Value(value) = &arg.kind else {
                continue;
            };
            let Operand::FromDirectory(suffix) = include_operand(value) else {
                continue;
            };
            let (line, column) = self.map.offset_to_line_col(value.span.start).to_one_based();
            self.parsed.routes.push(Registration {
                line,
                column,
                source: Source::WithRouting { kind, suffix },
            });
        }
    }
}

fn identifier(expr: &Expr<'_, '_>, expected: &str) -> bool {
    matches!(&expr.kind, ExprKind::Identifier(id) if id.as_str().eq_ignore_ascii_case(expected))
}
