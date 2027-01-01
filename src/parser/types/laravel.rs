//! Collect syntax only. Project metadata and competing helper declarations
//! are available once all files have been scanned.
mod actions;
mod policies;
mod queries;
use super::{
    Collector, Expr, ExprKind, NameContext, NameResolver, Operand, Receiver, Reference,
    ResolvedName, identifier, include_operand, unwrapped,
};
use crate::symbols::laravel::{ConfigPath, ProviderList, Registration, Source};
use crate::symbols::methods::ContainerRequest;
use php_ast::{
    Arg, ArgKind, BinaryOp, MethodCallExpr, MethodDecl, Program, StaticMethodCallExpr, StmtKind,
};

impl Collector<'_> {
    pub(super) fn container_request(&self, value: &Expr<'_, '_>) -> Option<Box<ContainerRequest>> {
        let ExprKind::FunctionCall(call) = &unwrapped(value).kind else {
            return None;
        };
        let [
            Arg {
                name: None,
                kind: ArgKind::Value(value),
                ..
            },
        ] = &call.args[..]
        else {
            return None;
        };
        let requested = super::classes::class_constant_name(&self.names, value)?;
        let Reference::Function { names, .. } = self.function_reference(call.name) else {
            return None;
        };
        let (local, global) = match names.as_slice() {
            [exact] => (None, exact),
            [local, global] => (Some(local.name.to_ascii_lowercase()), global),
            _ => return None,
        };
        let helper = ["app", "resolve"]
            .into_iter()
            .find(|h| global.name.eq_ignore_ascii_case(h))?;
        Some(Box::new(ContainerRequest::new(helper, local, requested)))
    }

    // Accept only a direct statement in commands(), outside nested
    // callbacks and conditions. Check the owning class after resolution.
    pub(super) fn command_load(&self, method: &MethodDecl<'_, '_>) -> Option<(u32, u32)> {
        for stmt in method.body?.stmts.iter() {
            if let StmtKind::Expression(expr) = &stmt.kind
                && let ExprKind::MethodCall(call) = &unwrapped(expr).kind
                && identifier(call.method, "load")
                && matches!(&unwrapped(call.object).kind, ExprKind::Variable(v) if v.as_str() == "this")
                && let [arg] = &call.args[..]
                && arg.name.is_none()
                && let ArgKind::Value(value) = &arg.kind
                && matches!(include_operand(value), Operand::FromDirectory(path) if path == "/Commands")
            {
                return Some(
                    self.map
                        .offset_to_line_col(call.method.span.start)
                        .to_one_based(),
                );
            }
        }
        None
    }

    pub(super) fn laravel_base_path(
        &mut self,
        operand: &Expr<'_, '_>,
        kind: &'static str,
        line: u32,
        column: u32,
    ) {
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
        let Some(path) = text
            .to_str()
            .and_then(crate::parser::original_utf8)
            .filter(|s| s.starts_with("routes/"))
        else {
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
            kind,
            source: Source::BasePath {
                local,
                path: path.into(),
            },
        });
    }

    pub(super) fn laravel_static_route(&mut self, call: &StaticMethodCallExpr<'_, '_>) {
        if identifier(call.method, "group")
            && let [attributes, file] = &call.args[..]
            && attributes.name.is_none()
            && let ArgKind::Value(value) = &attributes.kind
            && matches!(unwrapped(value).kind, ExprKind::Array(_))
            && route_facade(&self.names, call.class)
        {
            self.group_file(call.method, file);
        } else if let Some(action) = actions::argument(call.method, &call.args, true)
            && route_facade(&self.names, call.class)
        {
            self.controller_action(action);
        }
    }

    fn group_file(&mut self, method: &Expr<'_, '_>, arg: &Arg<'_, '_>) {
        if arg.name.is_none()
            && let ArgKind::Value(value) = &arg.kind
        {
            let (line, column) = self
                .map
                .offset_to_line_col(method.span.start)
                .to_one_based();
            self.laravel_base_path(value, "group", line, column);
        }
    }

    pub(super) fn laravel_routing(&mut self, call: &MethodCallExpr<'_, '_>) {
        if identifier(call.method, "group") {
            if let [file] = &call.args[..]
                && route_builder(&self.names, call.object)
            {
                self.group_file(call.method, file);
            }
            return;
        }
        if let Some(action) = actions::argument(call.method, &call.args, false) {
            if route_builder(&self.names, call.object) {
                self.controller_action(action);
            }
            return;
        }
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
        // A custom callback can replace web and API routing. Laravel
        // registers commands and broadcast channels independently.
        let mut custom_routing = false;
        for arg in call.args.iter() {
            let (Some(name), ArgKind::Value(value)) = (&arg.name, &arg.kind) else {
                return;
            };
            if name.parts_slice() == ["using"] && !matches!(unwrapped(value).kind, ExprKind::Null) {
                custom_routing = true;
            }
        }
        for arg in call.args.iter() {
            let Some(name) = &arg.name else { continue };
            let kind = match name.parts_slice() {
                ["web"] if !custom_routing => "web",
                ["api"] if !custom_routing => "api",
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
                kind,
                source: Source::WithRouting { suffix },
            });
        }
    }
}

pub(in crate::parser) fn route_registration(names: &NameResolver, expr: &Expr<'_, '_>) -> bool {
    let mut current = unwrapped(expr);
    while let ExprKind::MethodCall(call) = &current.kind {
        if actions::argument(call.method, &call.args, false).is_some()
            || identifier(call.method, "group")
        {
            return route_builder(names, call.object);
        }
        if ![
            "name",
            "middleware",
            "withoutMiddleware",
            "can",
            "where",
            "whereIn",
            "whereUuid",
            "whereNumber",
            "whereAlpha",
            "whereAlphaNumeric",
            "whereUlid",
        ]
        .iter()
        .any(|name| identifier(call.method, name))
        {
            return false;
        }
        current = unwrapped(call.object);
    }
    matches!(&current.kind, ExprKind::StaticMethodCall(call)
            if (actions::argument(call.method, &call.args, true).is_some()
                || identifier(call.method, "group")) && route_facade(names, call.class))
}

fn route_facade(names: &NameResolver, class: &Expr<'_, '_>) -> bool {
    let ExprKind::Name(n) = &class.kind else {
        return false;
    };
    matches!(names.resolve_name(n, NameContext::Class), ResolvedName::Fqn(name)
            if name.eq_ignore_ascii_case(r"Illuminate\Support\Facades\Route"))
}

// Only follow known registrar methods all the way back to the facade.
// Other Route methods can return a route, a URL, or a user-defined value.
fn route_builder(names: &NameResolver, object: &Expr<'_, '_>) -> bool {
    let mut current = unwrapped(object);
    loop {
        match &current.kind {
            ExprKind::MethodCall(call) if registrar(call.method, &call.args) => {
                current = unwrapped(call.object);
            }
            ExprKind::StaticMethodCall(call) => {
                return registrar(call.method, &call.args) && route_facade(names, call.class);
            }
            _ => return false,
        }
    }
}

fn registrar(method: &Expr<'_, '_>, args: &[Arg<'_, '_>]) -> bool {
    let [arg] = args else { return false };
    let ExprKind::Identifier(id) = &method.kind else {
        return false;
    };
    matches!(id.as_str(), "prefix" | "middleware" | "domain")
        && arg.name.is_none()
        && matches!(arg.kind, ArgKind::Value(_))
}

// Only consider an array returned by the file itself. A return inside a
// helper or a closure does not describe the file's configuration.
pub(super) fn provider_list(program: &Program<'_, '_>) -> Option<ProviderList> {
    let stmt = program
        .stmts
        .iter()
        .find(|stmt| matches!(stmt.kind, StmtKind::Return(_)))?;
    let StmtKind::Return(Some(value)) = &stmt.kind else {
        return None;
    };
    let ExprKind::Array(items) = &unwrapped(value).kind else {
        return None;
    };
    if items.iter().any(|item| {
        matches!(
            item.key.as_ref().map(|key| &key.kind),
            Some(ExprKind::String(key)) if key.to_str() == Some("providers")
        )
    }) {
        Some(ProviderList::Config)
    } else if items.iter().all(|item| item.key.is_none()) {
        Some(ProviderList::Bootstrap)
    } else {
        None
    }
}

pub(super) fn config_path(method: &MethodDecl<'_, '_>, names: &NameResolver) -> ConfigPath {
    match config_directory(method, names) {
        Some(dir) => ConfigPath::Custom(format!("{dir}/app.php")),
        None => ConfigPath::Unknown,
    }
}

// Laravel calls configPath() with no argument when loading configuration.
// Accept a single return anchored at $this->basePath and literal segments.
fn config_directory(method: &MethodDecl<'_, '_>, names: &NameResolver) -> Option<String> {
    let [stmt] = &method.body?.stmts[..] else {
        return None;
    };
    let StmtKind::Return(Some(value)) = &stmt.kind else {
        return None;
    };
    let parameter = match &method.params[..] {
        [] => None,
        [param] => {
            let ExprKind::String(default) = &param.default.as_ref()?.kind else {
                return None;
            };
            if !default.to_str()?.is_empty() {
                return None;
            }
            param.name.as_str()
        }
        _ => return None,
    };
    let is_parameter = |expr: &Expr<'_, '_>| matches!(&expr.kind, ExprKind::Variable(v) if Some(v.as_str()) == parameter);
    let mut current = unwrapped(value);
    let mut parts = Vec::new();
    while let ExprKind::Binary(op) = &current.kind
        && op.op == BinaryOp::Concat
    {
        let part = match &unwrapped(op.right).kind {
            ExprKind::String(text) => text.to_str()?,
            ExprKind::Name(name) => match names.resolve_name(name, NameContext::Const) {
                ResolvedName::Fqn(key) | ResolvedName::Fallback { global: key, .. }
                    if key == "DIRECTORY_SEPARATOR" =>
                {
                    "/"
                }
                _ => return None,
            },
            ExprKind::Ternary(expr)
                if parts.is_empty()
                    && is_parameter(expr.condition)
                    && is_parameter(expr.else_expr) =>
            {
                ""
            }
            _ => return None,
        };
        parts.push(part);
        current = unwrapped(op.left);
    }
    let ExprKind::PropertyAccess(access) = &current.kind else {
        return None;
    };
    if !matches!(&access.object.kind, ExprKind::Variable(v) if v.as_str() == "this")
        || !matches!(&access.property.kind, ExprKind::Identifier(id) if id.as_str() == "basePath")
    {
        return None;
    }
    let suffix: String = parts.into_iter().rev().collect();
    let dir = suffix.strip_prefix('/')?;
    if dir.len() > 4096
        || dir.contains(['\\', ':', '\0'])
        || dir.split('/').any(|p| matches!(p, "" | "." | ".."))
    {
        return None;
    }
    Some(dir.to_owned())
}

// These signatures use keys, columns, attributes or validation data. Never
// infer the receiver from a variable name or the final segment of a class.
pub(super) fn data_operation(
    names: &NameResolver,
    call: &super::Call,
    args: &[Arg<'_, '_>],
) -> Option<String> {
    let scoped = call.operator.is_scoped();
    let owner = match &call.receiver {
        Receiver::Named { name } => name,
        Receiver::Local { name } | Receiver::Parameter { name } if !scoped => name,
        _ => return None,
    }
    .to_ascii_lowercase();
    let method = call.name.as_ref()?.to_ascii_lowercase();
    if scoped && owner == r"illuminate\database\eloquent\casts\attribute" && method == "make" {
        return accessor_closures(args).then_some(owner);
    }
    if args
        .iter()
        .any(|a| a.name.is_some() || !matches!(a.kind, ArgKind::Value(_)))
    {
        return None;
    }
    let known = match (scoped, owner.as_str(), method.as_str()) {
        (
            false,
            r"illuminate\database\query\builder" | r"illuminate\database\eloquent\builder",
            "get",
        ) => args.len() == 1,
        (
            false,
            r"illuminate\support\collection"
            | r"illuminate\database\eloquent\collection"
            | r"illuminate\cache\repository",
            "get",
        )
        | (true, r"illuminate\support\facades\cache", "get") => key_read(args),
        (
            false,
            r"illuminate\database\eloquent\factories\factory"
            | r"illuminate\database\eloquent\builder",
            "make",
        ) => args.len() == 1,
        (true, r"illuminate\support\collection", "make") => args.len() == 1,
        (true, r"illuminate\support\facades\validator", "make")
        | (false, r"illuminate\validation\factory", "make") => (2..=4).contains(&args.len()),
        (true, r"illuminate\support\facades\route", "get") if args.len() == 2 => {
            let action = unwrapped(args[1].value()?);
            match &action.kind {
                ExprKind::Closure(_) | ExprKind::ArrowFunction(_) => true,
                ExprKind::Array(items)
                    if items.len() == 2
                        && items.iter().all(|i| {
                            i.key.is_none() && matches!(i.kind, php_ast::ArrayElementKind::Value(_))
                        }) =>
                {
                    super::classes::named_class_constant(names, items[0].value())
                        && matches!(unwrapped(items[1].value()).kind, ExprKind::String(_))
                }
                _ => {
                    super::classes::named_class_constant(names, action)
                        || actions::literal_controller(action)
                }
            }
        }
        (true, _, "make") => filament_factory(names, &owner, args),
        _ => false,
    };
    known.then_some(owner)
}

// Laravel can execute a default closure on a miss. Only accept visible
// defaults so the visitor can inspect any lookups in the fallback.
fn key_read(args: &[Arg<'_, '_>]) -> bool {
    match args {
        [_] => true,
        [_, default] => default.value().is_some_and(|value| {
            matches!(
                unwrapped(value).kind,
                ExprKind::Null
                    | ExprKind::Bool(_)
                    | ExprKind::Int(_)
                    | ExprKind::String(_)
                    | ExprKind::Array(_)
                    | ExprKind::Closure(_)
                    | ExprKind::ArrowFunction(_)
            )
        }),
        _ => false,
    }
}

// data_operation already excluded named and unpacked arguments.
fn filament_factory(names: &NameResolver, owner: &str, args: &[Arg<'_, '_>]) -> bool {
    let Some(first) = args.first().and_then(Arg::value).map(unwrapped) else {
        return false;
    };
    match owner {
        r"filament\tables\columns\textcolumn"
        | r"filament\infolists\components\textentry"
        | r"filament\tables\filters\selectfilter"
        | r"filament\forms\components\select"
        | r"filament\forms\components\textinput"
        | r"filament\forms\components\datepicker"
        | r"filament\actions\action"
        | r"filament\actions\testing\testaction"
        | r"filament\forms\components\textarea"
        | r"filament\infolists\components\repeatableentry"
        | r"filament\tables\filters\ternaryfilter"
        | r"filament\schemas\components\view"
        | r"filament\schemas\components\section"
        | r"filament\forms\components\toggle"
        | r"filament\forms\components\hidden"
        | r"filament\infolists\components\viewentry"
        | r"filament\tables\filters\filter"
        | r"filament\schemas\components\embeddedschema"
        | r"filament\schemas\components\tabs\tab" => {
            args.len() == 1 && matches!(first.kind, ExprKind::String(_))
        }
        r"filament\schemas\components\grid" => {
            args.len() == 1 && matches!(first.kind, ExprKind::Int(_) | ExprKind::Array(_))
        }
        r"filament\schemas\components\group" => {
            args.len() == 1
                && matches!(
                    first.kind,
                    ExprKind::Array(_) | ExprKind::Closure(_) | ExprKind::ArrowFunction(_)
                )
        }
        r"filament\schemas\components\livewire" => {
            args.len() == 2
                && super::classes::named_class_constant(names, first)
                && args[1]
                    .value()
                    .is_some_and(|v| matches!(unwrapped(v).kind, ExprKind::Array(_)))
        }
        r"filament\widgets\statsoverviewwidget\stat" => {
            args.len() == 2 && matches!(first.kind, ExprKind::String(_))
        }
        _ => false,
    }
}

// Accessors may contain nested container lookups. The visitor still walks
// each closure body, including both sides of a get/set pair.
fn accessor_closures(args: &[Arg<'_, '_>]) -> bool {
    let mut get = false;
    let mut set = false;
    for arg in args {
        match arg.name.as_ref().map(|name| name.parts_slice()) {
            Some(["get"]) if !get => get = true,
            Some(["set"]) if !set => set = true,
            _ => return false,
        }
        let ArgKind::Value(value) = &arg.kind else {
            return false;
        };
        if !matches!(
            unwrapped(value).kind,
            ExprKind::Closure(_) | ExprKind::ArrowFunction(_)
        ) {
            return false;
        }
    }
    get || set
}

// Only consider a migration returned directly by the file. The caller also
// requires the conventional database/migrations directory.
pub(in crate::parser) fn migration_methods(
    program: &Program<'_, '_>,
) -> Vec<(php_ast::Span, php_ast::Span)> {
    let mut names = NameResolver::new();
    let mut methods = Vec::new();
    for stmt in program.stmts.iter() {
        names.observe_stmt(stmt);
        let StmtKind::Return(Some(value)) = &stmt.kind else {
            continue;
        };
        let ExprKind::New(new) = &unwrapped(value).kind else {
            continue;
        };
        let ExprKind::AnonymousClass(class) = &new.class.kind else {
            continue;
        };
        let Some(parent) = &class.extends else {
            continue;
        };
        if !matches!(names.resolve_name(parent, NameContext::Class), ResolvedName::Fqn(n)
            if n.eq_ignore_ascii_case(r"Illuminate\Database\Migrations\Migration"))
        {
            continue;
        }
        for member in class.body.members.iter() {
            if let php_ast::ClassMemberKind::Method(method) = &member.kind
                && let Some(name) = method.name.as_str()
                && (name.eq_ignore_ascii_case("up") || name.eq_ignore_ascii_case("down"))
                && method.params.is_empty()
                && method.body.is_some()
            {
                methods.push((method.name.span, member.span));
            }
        }
    }
    methods
}
