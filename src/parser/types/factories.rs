//! Recognise private methods that always return literal closures.
//! Restrict lookup to the declaring class so overrides cannot change the result.
use super::{ClassDecl, ClassMemberKind, Collector, Expr, ExprKind, HashMap, Receiver, unwrapped};
use php_ast::{
    Stmt, StmtKind, Visibility,
    visitor::{self, Visitor},
};
use std::ops::ControlFlow;

#[derive(PartialEq)]
pub(super) enum Dispatch {
    Instance,
    Static,
}

pub(super) type Factories = HashMap<String, Dispatch>;

pub(super) fn collect(class: &ClassDecl<'_, '_>) -> Option<Factories> {
    let mut factories = HashMap::new();
    for member in class.body.members.iter() {
        let ClassMemberKind::Method(method) = &member.kind else {
            continue;
        };
        if matches!(method.modifiers.visibility, Some(Visibility::Private))
            && !method.by_ref
            && let Some(body) = method.body
            && let Some(last) = body.stmts.last()
            && returns_closure(last)
            && ClosureReturns::default().visit_block(body).is_continue()
            && let Some(name) = method.name.as_str()
        {
            let dispatch = if method.modifiers.is_static {
                Dispatch::Static
            } else {
                Dispatch::Instance
            };
            factories.insert(name.to_ascii_lowercase(), dispatch);
        }
    }
    (!factories.is_empty()).then_some(factories)
}

impl Collector<'_> {
    pub(super) fn closure_source(&self, value: &Expr<'_, '_>) -> bool {
        if literal(value) {
            return true;
        }
        let Some(factories) = self
            .scope
            .owner
            .and_then(|i| self.closure_factories.get(&i))
        else {
            return false;
        };
        let (method, dispatch) = match &unwrapped(value).kind {
            ExprKind::StaticMethodCall(call)
                if matches!(self.receiver(call.class), Receiver::Current { .. }) =>
            {
                (call.method, Dispatch::Static)
            }
            ExprKind::MethodCall(call)
                if matches!(
                    self.instance_receiver(call.object),
                    Receiver::This { scope: Some(_) }
                ) =>
            {
                (call.method, Dispatch::Instance)
            }
            _ => return false,
        };
        matches!(&method.kind, ExprKind::Identifier(id)
            if factories.get(&id.as_str().to_ascii_lowercase()) == Some(&dispatch))
    }
}

pub(super) fn literal(expr: &Expr<'_, '_>) -> bool {
    matches!(
        unwrapped(expr).kind,
        ExprKind::Closure(_) | ExprKind::ArrowFunction(_)
    )
}

fn returns_closure(stmt: &Stmt<'_, '_>) -> bool {
    matches!(&stmt.kind, StmtKind::Return(Some(value)) if literal(value))
}

// Check early returns, including those in catch and finally blocks.
// Nested closures have independent returns and yields.
#[derive(Default)]
struct ClosureReturns {
    depth: usize,
}

impl<'arena, 'src> Visitor<'arena, 'src> for ClosureReturns {
    type Break = ();

    fn visit_stmt(&mut self, stmt: &Stmt<'arena, 'src>) -> ControlFlow<()> {
        if matches!(
            stmt.kind,
            StmtKind::Function(_) | StmtKind::Class(_) | StmtKind::Trait(_) | StmtKind::Enum(_)
        ) {
            return ControlFlow::Continue(());
        }
        if self.depth >= 128 || (matches!(stmt.kind, StmtKind::Return(_)) && !returns_closure(stmt))
        {
            return ControlFlow::Break(());
        }
        self.depth += 1;
        visitor::walk_stmt(self, stmt)?;
        self.depth -= 1;
        ControlFlow::Continue(())
    }

    fn visit_expr(&mut self, expr: &Expr<'arena, 'src>) -> ControlFlow<()> {
        if self.depth >= 128 || matches!(expr.kind, ExprKind::Yield(_)) {
            return ControlFlow::Break(());
        }
        if !matches!(
            expr.kind,
            ExprKind::Closure(_) | ExprKind::ArrowFunction(_) | ExprKind::AnonymousClass(_)
        ) {
            self.depth += 1;
            visitor::walk_expr(self, expr)?;
            self.depth -= 1;
        }
        ControlFlow::Continue(())
    }
}
