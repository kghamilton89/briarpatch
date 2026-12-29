use std::ops::{ControlFlow, Range};

use mago_allocator::LocalArena;
use mago_database::file::FileId;
use mago_span::HasSpan;
use mago_syntax::{cst::Node, parser::parse_file_content};
use php_ast::{
    ClassMember, ClassMemberKind, Expr, ExprKind, Stmt, StmtKind,
    visitor::{self, Visitor},
};
use php_rs_parser::{ParseOptions, ParserContext, PhpVersion};

#[derive(Default, Debug)]
pub struct Evidence {
    pub nodes: Vec<(&'static str, Range<usize>)>,
    pub errors: Vec<Range<usize>>,
}

// Timed passes only ask whether parsing succeeded. Fixture runs also collect
// byte ranges, including any zero-width missing tokens in recovered trees.
type Parse = dyn FnMut(&str, Option<&mut Evidence>) -> bool;

pub fn parser(name: &str) -> Box<Parse> {
    match name {
        "mago" => {
            let mut arena = LocalArena::new();
            let id = FileId::new(b"input.php");
            Box::new(move |source, evidence| {
                arena.reset();
                let program = parse_file_content(&arena, id, source.as_bytes());
                if let Some(out) = evidence {
                    for error in program.errors.iter() {
                        out.errors.push(range(error.span()));
                    }
                    visit_mago(Node::Program(program), out);
                }
                program.errors.is_empty()
            })
        }
        "php-rs" => {
            let mut php = ParserContext::new();
            php.set_options(ParseOptions::default().version(PhpVersion::Php85));
            Box::new(move |source, evidence| {
                let result = php.reparse(source);
                if let Some(out) = evidence {
                    for error in &result.errors {
                        out.errors.push(php_range(error.span()));
                    }
                    let _ = out.visit_program(&result.program);
                }
                result.errors.is_empty() && !result.errors_truncated
            })
        }
        "tree-sitter" => {
            let mut tree = tree_sitter::Parser::new();
            tree.set_language(&tree_sitter_php::LANGUAGE_PHP.into())
                .unwrap();
            Box::new(move |source, evidence| {
                let parsed = tree.parse(source, None).expect("parser stopped");
                let root = parsed.root_node();
                if let Some(out) = evidence {
                    visit_tree(root, out);
                }
                !root.has_error()
            })
        }
        _ => panic!("unknown parser {name}"),
    }
}

fn range(span: mago_span::Span) -> Range<usize> {
    span.start.offset as usize..span.end.offset as usize
}

fn visit_mago(node: Node, out: &mut Evidence) {
    let kind = match node {
        Node::Function(_) => Some("function"),
        Node::Method(_) => Some("method"),
        Node::If(_) => Some("if"),
        Node::Closure(_) => Some("closure"),
        Node::ArrowFunction(_) => Some("arrow"),
        Node::Match(_) => Some("match"),
        _ => None,
    };
    if let Some(kind) = kind {
        out.nodes.push((kind, range(node.span())));
    }
    for child in node.children() {
        visit_mago(child, out);
    }
}

fn visit_tree(node: tree_sitter::Node, out: &mut Evidence) {
    if node.is_error() || node.is_missing() {
        out.errors.push(node.byte_range());
    }
    let kind = match node.kind() {
        "function_definition" => Some("function"),
        "method_declaration" => Some("method"),
        "if_statement" => Some("if"),
        "anonymous_function" => Some("closure"),
        "arrow_function" => Some("arrow"),
        "match_expression" => Some("match"),
        _ => None,
    };
    if let Some(kind) = kind {
        out.nodes.push((kind, node.byte_range()));
    }
    for child in node.children(&mut node.walk()) {
        visit_tree(child, out);
    }
}

fn php_range(span: php_ast::Span) -> Range<usize> {
    span.start as usize..span.end as usize
}

impl<'arena, 'src> Visitor<'arena, 'src> for Evidence {
    type Break = ();

    fn visit_stmt(&mut self, stmt: &Stmt<'arena, 'src>) -> ControlFlow<()> {
        match stmt.kind {
            StmtKind::Function(_) => self.nodes.push(("function", php_range(stmt.span))),
            StmtKind::If(_) => self.nodes.push(("if", php_range(stmt.span))),
            _ => {}
        }
        visitor::walk_stmt(self, stmt)
    }

    fn visit_class_member(&mut self, member: &ClassMember<'arena, 'src>) -> ControlFlow<()> {
        if matches!(member.kind, ClassMemberKind::Method(_)) {
            self.nodes.push(("method", php_range(member.span)));
        }
        visitor::walk_class_member(self, member)
    }

    fn visit_expr(&mut self, expr: &Expr<'arena, 'src>) -> ControlFlow<()> {
        let kind = match expr.kind {
            ExprKind::Closure(_) => Some("closure"),
            ExprKind::ArrowFunction(_) => Some("arrow"),
            ExprKind::Match(_) => Some("match"),
            _ => None,
        };
        if let Some(kind) = kind {
            self.nodes.push((kind, php_range(expr.span)));
        }
        visitor::walk_expr(self, expr)
    }
}
