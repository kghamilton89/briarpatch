//! Follow only concrete Query Builder methods returning the builder itself.
//! Keep this evidence separate from general method resolution.
use super::{
    Arg, ArgKind, Collector, Expr, ExprKind, MethodCallExpr, Receiver, identifier, unwrapped,
};
use crate::symbols::{
    classes::{DB_FACADE, QUERY_BUILDER},
    methods::{Call, Operator},
};

impl Collector<'_> {
    pub(in crate::parser::types) fn query_read(
        &self,
        call: &Call,
        object: &Expr<'_, '_>,
        args: &[Arg<'_, '_>],
    ) -> Option<&'static str> {
        if self.class_review.is_none()
            || !matches!(call.operator, Operator::Instance)
            || !matches!(call.receiver, Receiver::Dynamic)
            || !call.name.as_deref()?.eq_ignore_ascii_case("get")
            || args.len() != 1
            || !positional(args)
        {
            return None;
        }
        let mut root = unwrapped(object);
        while let ExprKind::MethodCall(link) = &root.kind {
            if !preserves_builder(link) {
                return None;
            }
            root = unwrapped(link.object);
        }
        if let ExprKind::StaticMethodCall(start) = &root.kind {
            let valid = (identifier(start.method, "table") && (1..=2).contains(&start.args.len()))
                || (identifier(start.method, "query") && start.args.is_empty());
            return (valid && positional(&start.args)
                && matches!(self.receiver(start.class), Receiver::Named { name } if name.eq_ignore_ascii_case(DB_FACADE)))
                .then_some(DB_FACADE);
        }
        match self.instance_receiver(root) {
            Receiver::Named { name } | Receiver::Parameter { name } | Receiver::Local { name }
                if name.eq_ignore_ascii_case(QUERY_BUILDER) =>
            {
                Some(QUERY_BUILDER)
            }
            _ => None,
        }
    }
}

fn positional(args: &[Arg<'_, '_>]) -> bool {
    args.iter()
        .all(|arg| arg.name.is_none() && matches!(arg.kind, ArgKind::Value(_)))
}

fn preserves_builder(link: &MethodCallExpr<'_, '_>) -> bool {
    let ExprKind::Identifier(method) = &link.method.kind else {
        return false;
    };
    let n = link.args.len();
    let valid = match method.as_str() {
        "select" | "distinct" | "groupBy" => true,
        "addSelect" => n > 0,
        "from" | "selectRaw" | "orderBy" | "orderByRaw" | "whereNotNull" | "groupByRaw" => {
            (1..=2).contains(&n)
        }
        "where" | "whereColumn" => (1..=4).contains(&n),
        "whereIn" | "whereBetween" | "whereDate" => (2..=4).contains(&n),
        "whereNull" | "whereRaw" | "orWhere" | "havingRaw" => (1..=3).contains(&n),
        "whereNotIn" => (2..=3).contains(&n),
        "join" => (2..=6).contains(&n),
        "leftJoin" => (2..=4).contains(&n),
        "latest" | "oldest" => n <= 1,
        "limit" | "take" | "offset" | "orderByDesc" => n == 1,
        _ => false,
    };
    valid && positional(&link.args)
}
