//! Record only operands in class positions. Imports alone and bare constants
//! do not establish that the importing file refers to a declaration.
use super::{
    BinaryOp, CallableCreateKind, ClassUse, Collector, Expr, ExprKind, Name, Relation, Resolution,
};

impl Collector<'_> {
    pub(super) fn expression_class(&mut self, expr: &Expr<'_, '_>) {
        use ClassUse::*;
        let (kind, operand) = match &expr.kind {
            ExprKind::New(new) => (New, new.class),
            ExprKind::Binary(op) if op.op == BinaryOp::Instanceof => (Instanceof, op.right),
            ExprKind::StaticMethodCall(call) => (StaticCall, call.class),
            ExprKind::StaticMethodCallDynamic(call) => (StaticCall, call.class),
            ExprKind::CallableCreate(call) => match &call.kind {
                CallableCreateKind::StaticMethod { class, .. } => (StaticCallable, *class),
                _ => return,
            },
            ExprKind::StaticPropertyAccess(access) => (StaticProperty, access.class),
            ExprKind::StaticPropertyAccessDynamic { class, .. } => (StaticProperty, *class),
            ExprKind::ClassConstAccess(access) => {
                let kind = match &access.member.kind {
                    ExprKind::Identifier(id) if id.as_str().eq_ignore_ascii_case("class") => {
                        ClassName
                    }
                    _ => ClassConstant,
                };
                (kind, access.class)
            }
            ExprKind::ClassConstAccessDynamic { class, .. } => (ClassConstant, *class),
            _ => return,
        };
        match &operand.kind {
            ExprKind::Name(name) => self.named_class(kind, name),
            _ => self.class_reference(kind, None, operand.span.start),
        }
    }

    pub(super) fn named_class(&mut self, kind: ClassUse, name: &Name<'_, '_>) {
        self.class_reference(kind, self.type_name(name), name.span().start);
    }

    fn class_reference(&mut self, kind: ClassUse, name: Option<String>, offset: u32) {
        let (line, column) = self.map.offset_to_line_col(offset).to_one_based();
        self.parsed.class_references.push(Relation {
            kind,
            name,
            line,
            column,
            resolution: Resolution::Incomplete,
        });
    }
}
