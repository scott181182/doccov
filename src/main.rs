use std::{collections::HashSet, path::PathBuf};

use clap::Parser as CommandParser;
use oxc_allocator::Allocator;
use oxc_parser::Parser as OxcParser;
use oxc_ast::ast::{Program, SourceType};
use oxc_semantic::SemanticBuilder;
use oxc_traverse::{Ancestor, Traverse, traverse_mut};



#[derive(CommandParser, Debug)]
#[command(version, about)]
struct CliProgram {
    filenames: Vec<PathBuf>,

    #[arg(long)]
    cwd: Option<PathBuf>,
}

fn get_commentable_ancestor_span(ancestor: &Ancestor) -> Option<u32> {
    match ancestor {
        Ancestor::ExportNamedDeclarationDeclaration(decl) => {
            Some(decl.span().start)
        },
        _ => None,
    }
}

#[derive(Debug)]
struct DocumentationNode {
    name: String,
    location: u32,
    documented: bool,
}
impl DocumentationNode {
    fn new(name: String, location: u32, documented: bool) -> Self {
        Self { name, location, documented }
    }
}

#[derive(Debug, Default)]
struct DocumentationGroup {
    nodes: boxcar::Vec<DocumentationNode>,
}
impl DocumentationGroup {
    pub fn count(&self) -> usize { self.nodes.count() }
    pub fn count_documented(&self) -> usize {
        self.nodes.iter().filter(|(_idx, n)| n.documented).count()
    }

    pub fn ratio_documented(&self) -> f64 {
        let total = self.count();
        if total == 0 {
            0.0
        } else {
            self.count_documented() as f64 / total as f64
        }
    }
    
    pub fn push_documented(&self, name: String, location: u32) {
        self.nodes.push(DocumentationNode::new(name, location, true));
    }
    pub fn push_undocumented(&self, name: String, location: u32) {
        self.nodes.push(DocumentationNode::new(name, location, false));
    }
}

#[derive(Debug, Default)]
struct DocVisitor {
    doc_attachments: HashSet<u32>,
    functions: DocumentationGroup,
    interfaces: DocumentationGroup,
    variables: DocumentationGroup,
}

impl DocVisitor {
    fn from_program(program: &Program) -> Self {
        let doc_attachments = program.comments.iter()
            .filter_map(|c| if c.is_jsdoc() { Some(c.attached_to) } else { None })
            .collect::<HashSet<u32>>();

        Self {
            doc_attachments,
            ..Default::default()
        }
    }

    fn is_node_documented(&self, node_start: u32, ctx: &oxc_traverse::TraverseCtx<'_, ()>, ) -> bool {
        self.doc_attachments.contains(&node_start) ||
            ctx.ancestors().any(|a| {
                if let Some(ancestor_start) = get_commentable_ancestor_span(&a) {
                    self.doc_attachments.contains(&ancestor_start)
                } else {
                    false
                }
            })
    }

    pub fn print_summary(&self, indent: Option<u32>) -> String {
        let indent = indent.unwrap_or(0);
        let indent_str = " ".repeat(indent as usize);

        format!(
            "{}Functions: {}/{} documented ({:.2}%)\n{}Interfaces: {}/{} documented ({:.2}%)",
            indent_str,
            self.functions.count_documented(),
            self.functions.count(),
            self.functions.ratio_documented() * 100.0,
            indent_str,
            self.interfaces.count_documented(),
            self.interfaces.count(),
            self.interfaces.ratio_documented() * 100.0,
        )
    }
}


impl Traverse<'_, ()> for DocVisitor {
    fn enter_declaration(&mut self, node: &mut oxc_ast::ast::Declaration<'_>, ctx: &mut oxc_traverse::TraverseCtx<'_, ()>) {
        let (group, name_opt, span) = match node {
            oxc_ast::ast::Declaration::VariableDeclaration(v) => (
                &self.variables,
                v.declarations.first().and_then(|d| d.id.get_identifier_name()).map(|id| id.to_string()),
                v.span
            ),
            oxc_ast::ast::Declaration::FunctionDeclaration(f) => (&self.functions, f.name().map(|n| n.to_string()), f.span),
            // oxc_ast::ast::Declaration::ClassDeclaration(class) => todo!(),
            oxc_ast::ast::Declaration::TSInterfaceDeclaration(i) => (&self.interfaces, Some(i.id.name.to_string()), i.span),
            // oxc_ast::ast::Declaration::TSTypeAliasDeclaration(tstype_alias_declaration) => todo!(),
            // oxc_ast::ast::Declaration::TSEnumDeclaration(tsenum_declaration) => todo!(),
            // oxc_ast::ast::Declaration::TSModuleDeclaration(tsmodule_declaration) => todo!(),
            // oxc_ast::ast::Declaration::TSImportEqualsDeclaration(tsimport_equals_declaration) => todo!(),
            _ => return,
        };

        if self.is_node_documented(span.start, ctx) {
            group.push_documented(
                name_opt.unwrap_or("<anonymous>".to_string()),
                span.start,
            );
        } else {
            group.push_undocumented(
                name_opt.unwrap_or("<anonymous>".to_string()),
                span.start,
            );
        }
    }
}

fn main() {
    let app = CliProgram::parse();

    if let Some(cwd) = &app.cwd {
        std::env::set_current_dir(cwd).unwrap();
    }

    let allocator = Allocator::default();

    for filename in &app.filenames {
        let source_type = match SourceType::from_extension(
            filename.extension().and_then(|ext| ext.to_str()).unwrap_or(""),
        ) {
            Ok(st) => st,
            Err(_) => {
                eprintln!("Unsupported file extension: {:?}", filename);
                continue;
            },
        };

        let src = std::fs::read_to_string(&filename)
            .expect(&format!("Could not read source file {:?}", filename));
        let parser = OxcParser::new(&allocator, &src, source_type);
        let parse_result = parser.parse();

        let mut program = parse_result.program;
        let semantic_result = SemanticBuilder::new().build(&program);
        let scoping = semantic_result.semantic.into_scoping();

        let mut visitor = DocVisitor::from_program(&program);
        traverse_mut(&mut visitor, &allocator, &mut program, scoping, ());

        let filename_str = filename.to_str().unwrap();
        println!("{}:", filename_str);
        visitor.print_summary(Some(4));
    }
}
