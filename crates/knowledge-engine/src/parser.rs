use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result};
use tree_sitter::{Language, Node as AstNode, Parser};

use crate::chunk::{self, Passage};
use crate::model::{Edge, Evidence, Node, Reference, Source, file_id, stable_id};
use crate::native::{self, Extractor};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Syntax {
    Rust,
    JavaScript,
    TypeScript,
    Tsx,
    Python,
    Go,
    Java,
    CSharp,
    C,
    Cpp,
    Sql,
}

impl Syntax {
    fn from_path(path: &str) -> Option<Self> {
        match extension(path).as_str() {
            "rs" => Some(Self::Rust),
            "js" | "jsx" | "mjs" | "cjs" => Some(Self::JavaScript),
            "ts" | "mts" | "cts" => Some(Self::TypeScript),
            "tsx" => Some(Self::Tsx),
            "py" | "pyi" => Some(Self::Python),
            "go" => Some(Self::Go),
            "java" => Some(Self::Java),
            "cs" | "csx" => Some(Self::CSharp),
            "c" => Some(Self::C),
            "h" | "cpp" | "cc" | "cxx" | "c++" | "hpp" | "hh" | "hxx" | "h++" => Some(Self::Cpp),
            "sql" => Some(Self::Sql),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::JavaScript => "javascript",
            Self::TypeScript | Self::Tsx => "typescript",
            Self::Python => "python",
            Self::Go => "go",
            Self::Java => "java",
            Self::CSharp => "csharp",
            Self::C => "c",
            Self::Cpp => "cpp",
            Self::Sql => "sql",
        }
    }

    fn language(self) -> Language {
        match self {
            Self::Rust => tree_sitter_rust::LANGUAGE.into(),
            Self::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
            Self::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Self::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Self::Python => tree_sitter_python::LANGUAGE.into(),
            Self::Go => tree_sitter_go::LANGUAGE.into(),
            Self::Java => tree_sitter_java::LANGUAGE.into(),
            Self::CSharp => tree_sitter_c_sharp::LANGUAGE.into(),
            Self::C => tree_sitter_c::LANGUAGE.into(),
            Self::Cpp => tree_sitter_cpp::LANGUAGE.into(),
            Self::Sql => tree_sitter_sequel::LANGUAGE.into(),
        }
    }
}

#[derive(Default)]
pub(crate) struct SourceParser {
    parsers: HashMap<Syntax, Parser>,
}

impl SourceParser {
    pub fn parse(&mut self, path: &str, text: &str, hash: &str) -> Result<Source> {
        let mut source = Source::default();
        let name = path.rsplit('/').next().unwrap_or(path);
        let mut file = Node::new(file_id(path), name, "file");
        file.path = Some(path.into());
        file.line = Some(1);
        file.end_line = Some(chunk::newline_count(text) + 1);
        file.content_hash = Some(hash.into());

        if matches!(
            extension(path).as_str(),
            "md" | "markdown" | "mdx" | "rst" | "txt"
        ) || name == "README"
        {
            file.kind = "document".into();
            chunk::markdown(&mut source, &file, text, None);
            source.nodes.push(file);
            return Ok(source);
        }

        let Some(syntax) = Syntax::from_path(path) else {
            source.chunks.extend(chunk::split(Passage {
                node: &file,
                text,
                line: 1,
                scope: "code",
                document: None,
                section: None,
            }));
            source.nodes.push(file);
            return Ok(source);
        };

        if let std::collections::hash_map::Entry::Vacant(entry) = self.parsers.entry(syntax) {
            let mut parser = Parser::new();
            parser.set_language(&syntax.language())?;
            entry.insert(parser);
        }
        let root = self
            .parsers
            .get_mut(&syntax)
            .context("구문 분석기가 초기화되지 않았습니다")?
            .parse(text, None)
            .context("소스 구문 분석을 완료하지 못했습니다")?;
        let root = root.root_node();
        source.syntax_error = root.has_error();
        file.language = Some(syntax.name().into());
        file.qualified_name = native::file_namespace(syntax, root, text);
        source.nodes.push(file);
        self.extract(syntax, path, text, root, &mut source);
        Ok(source)
    }

    fn extract(
        &self,
        syntax: Syntax,
        path: &str,
        text: &str,
        root: AstNode<'_>,
        source: &mut Source,
    ) {
        let mut pending = vec![(root, 0, None::<String>)];
        let mut ordinals = HashMap::<String, usize>::new();
        let mut covered = Vec::new();
        let mut native = Extractor::new(syntax, text);
        while let Some((ast, parent, impl_scope)) = pending.pop() {
            let mut owner = parent;
            let mut impl_scope = impl_scope;
            if ast.kind() == "impl_item" {
                impl_scope = field(ast, "type", text).map(str::to_owned);
                if let (Some(implementer), Some(trait_name)) =
                    (impl_scope.as_deref(), field(ast, "trait", text))
                {
                    let line = ast.start_position().row + 1;
                    source.references.push(reference(
                        &source.nodes[parent].id,
                        trait_name,
                        "implements",
                        path,
                        line,
                    ));
                    source.references.push(reference(
                        &source.nodes[parent].id,
                        implementer,
                        "references",
                        path,
                        line,
                    ));
                }
            }
            native.observe(ast);
            let declared = native.declaration(ast, &source.nodes[parent]).or_else(|| {
                declaration(
                    syntax,
                    ast,
                    text,
                    &source.nodes[parent],
                    impl_scope.as_deref(),
                )
                .map(|(name, kind)| native::Declaration::new(name, kind))
            });
            if let Some(declared) = declared {
                let (name, kind) = (declared.name, declared.kind);
                let line = ast.start_position().row + 1;
                let end_line = ast.end_position().row + usize::from(ast.end_position().column > 0);
                let module = source.nodes[parent]
                    .qualified_name
                    .as_deref()
                    .or(impl_scope.as_deref());
                let qualified = declared.qualified(module);
                let identity = format!("{path}:{kind}:{qualified}");
                let ordinal = ordinals.entry(identity.clone()).or_default();
                *ordinal += 1;
                let id = stable_id("symbol", &format!("{identity}:{ordinal}"));
                let mut symbol = Node::new(id, name, kind);
                symbol.path = Some(path.into());
                symbol.line = Some(line);
                symbol.end_line = Some(end_line.max(line));
                symbol.language = Some(syntax.name().into());
                symbol.qualified_name = Some(qualified);
                symbol.arity = declared.arity;
                symbol.signature = Some(signature(ast, text));
                symbol.documentation = documentation(ast, text);
                let code = node_text(ast, text);
                symbol.content_hash = Some(blake3::hash(code.as_bytes()).to_hex().to_string());
                if matches!(
                    kind,
                    "function"
                        | "method"
                        | "constructor"
                        | "variable"
                        | "constant"
                        | "property"
                        | "query"
                ) {
                    covered.push(ast.byte_range());
                    source.chunks.extend(chunk::split(Passage {
                        node: &symbol,
                        text: code,
                        line,
                        scope: "code",
                        document: None,
                        section: None,
                    }));
                } else if let Some(signature) = &symbol.signature {
                    source.chunks.extend(chunk::split(Passage {
                        node: &symbol,
                        text: signature,
                        line,
                        scope: "code",
                        document: None,
                        section: None,
                    }));
                }
                source.edges.push(Edge::new(
                    &source.nodes[parent].id,
                    &symbol.id,
                    "contains",
                    Evidence::observed("tree_sitter", Some(path), Some(line)),
                ));
                owner = source.nodes.len();
                source.nodes.push(symbol);
            }
            let line = ast.start_position().row + 1;
            let owner_node = &source.nodes[owner];
            for relation in native.relations(ast, owner_node).into_iter().chain(
                relation(syntax, ast, text)
                    .into_iter()
                    .map(|(kind, target)| native::Relation::new(kind, target)),
            ) {
                if !relation.target.is_empty() && relation.target.len() <= 512 {
                    let from = if relation.kind == "imports" {
                        &source.nodes[0].id
                    } else {
                        &owner_node.id
                    };
                    let mut edge = reference(from, &relation.target, relation.kind, path, line);
                    edge.arity = relation.arity;
                    edge.alias = relation.alias;
                    source.references.push(edge);
                }
            }
            let mut walk = ast.walk();
            let mut children: Vec<_> = ast.named_children(&mut walk).collect();
            while let Some(child) = children.pop() {
                pending.push((child, owner, impl_scope.clone()));
            }
        }

        // 청크로 추출한 선언 외에도 import, 주석, 모듈 전역 코드를 찾을 수 있다.
        let mut cursor = 0;
        let mut line = 1;
        covered.sort_unstable_by_key(|span| span.start);
        for span in covered
            .into_iter()
            .chain(std::iter::once(text.len()..text.len()))
        {
            if cursor < span.start {
                source.chunks.extend(chunk::split(Passage {
                    node: &source.nodes[0],
                    text: &text[cursor..span.start],
                    line,
                    scope: "code",
                    document: None,
                    section: None,
                }));
            }
            if span.end > cursor {
                line += chunk::newline_count(&text[cursor..span.end]);
                cursor = span.end;
            }
        }
    }
}

fn extension(path: &str) -> String {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

pub(crate) fn node_text<'a>(node: AstNode<'_>, text: &'a str) -> &'a str {
    text.get(node.byte_range()).unwrap_or("")
}

pub(crate) fn field<'a>(node: AstNode<'_>, field: &str, text: &'a str) -> Option<&'a str> {
    node.child_by_field_name(field)
        .map(|child| node_text(child, text))
        .filter(|text| !text.is_empty())
}

fn declaration<'a>(
    syntax: Syntax,
    ast: AstNode<'_>,
    text: &'a str,
    parent: &Node,
    impl_scope: Option<&str>,
) -> Option<(&'a str, &'static str)> {
    let kind = match ast.kind() {
        "function_item"
        | "function_signature_item"
        | "function_definition"
        | "function_declaration"
        | "generator_function_declaration"
        | "function_signature" => {
            if impl_scope.is_some()
                || matches!(parent.kind.as_str(), "class" | "interface" | "trait")
            {
                "method"
            } else {
                "function"
            }
        }
        "method_definition"
        | "method_signature"
        | "method_declaration"
        | "abstract_method_signature" => "method",
        "struct_item" => "struct",
        "enum_item" | "enum_declaration" => "enum",
        "trait_item" => "trait",
        "mod_item" => "module",
        "type_item" | "type_alias_declaration" => "type",
        "class_definition" | "class_declaration" | "abstract_class_declaration" => "class",
        "interface_declaration" => "interface",
        "internal_module" => "module",
        "const_item" | "const_spec" => "constant",
        "static_item" | "var_spec" => "variable",
        "variable_declarator" => match ast.child_by_field_name("value").map(|node| node.kind()) {
            Some("arrow_function" | "function_expression" | "generator_function") => "function",
            _ => "variable",
        },
        "type_spec" if syntax == Syntax::Go => {
            match ast.child_by_field_name("type").map(|node| node.kind()) {
                Some("struct_type") => "struct",
                Some("interface_type") => "interface",
                _ => "type",
            }
        }
        "package_clause" if syntax == Syntax::Go => {
            let name = ast.named_child(0).map(|node| node_text(node, text))?;
            return Some((name, "package"));
        }
        _ => return None,
    };
    if matches!(kind, "variable" | "constant")
        && matches!(parent.kind.as_str(), "function" | "method")
    {
        return None;
    }
    let name = field(ast, "name", text)?;
    (!name.is_empty() && name.len() <= 256).then_some((name, kind))
}

fn relation<'a>(syntax: Syntax, ast: AstNode<'_>, text: &'a str) -> Vec<(&'static str, &'a str)> {
    let kind = ast.kind();
    let import = match syntax {
        Syntax::Rust if kind == "use_declaration" => field(ast, "argument", text).or_else(|| {
            node_text(ast, text)
                .split_once("use ")
                .map(|(_, target)| target.trim_end_matches(';').trim())
        }),
        Syntax::Rust if kind == "mod_item" && ast.child_by_field_name("body").is_none() => {
            field(ast, "name", text)
        }
        Syntax::Go if kind == "import_spec" => field(ast, "path", text),
        Syntax::Python if kind == "import_from_statement" => field(ast, "module_name", text),
        Syntax::Python if kind == "import_statement" => {
            return node_text(ast, text)
                .strip_prefix("import ")
                .into_iter()
                .flat_map(|names| {
                    names
                        .split(',')
                        .filter_map(|name| name.split_whitespace().next())
                        .map(|name| ("imports", name))
                })
                .collect();
        }
        Syntax::JavaScript | Syntax::TypeScript | Syntax::Tsx if kind == "import_statement" => {
            field(ast, "source", text)
        }
        _ => None,
    };
    if let Some(target) = import {
        return vec![("imports", target.trim_matches(['"', '\'', '`']))];
    }
    if kind == "export_statement"
        && let Some(target) = field(ast, "source", text)
    {
        return vec![("exports", target.trim_matches(['"', '\'', '`']))];
    }
    if !matches!(syntax, Syntax::C | Syntax::Cpp)
        && matches!(kind, "call_expression" | "call" | "macro_invocation")
        && let Some(target) = field(ast, "function", text).or_else(|| field(ast, "macro", text))
    {
        return vec![("calls", target)];
    }
    if matches!(
        kind,
        "extends_clause" | "implements_clause" | "class_heritage"
    ) {
        let mut walk = ast.walk();
        return ast
            .named_children(&mut walk)
            .filter(|node| {
                matches!(
                    node.kind(),
                    "identifier" | "type_identifier" | "member_expression" | "generic_type"
                )
            })
            .map(|node| {
                (
                    if kind == "implements_clause" {
                        "implements"
                    } else {
                        "extends"
                    },
                    node_text(node, text),
                )
            })
            .collect();
    }
    Vec::new()
}

fn reference(owner: &str, target: &str, kind: &str, path: &str, line: usize) -> Reference {
    let mut evidence = Evidence::observed("tree_sitter", Some(path), Some(line));
    evidence.detail = Some(target.to_owned());
    Reference {
        owner: owner.into(),
        target: target.into(),
        kind: kind.into(),
        evidence,
        arity: None,
        alias: None,
    }
}

fn signature(ast: AstNode<'_>, text: &str) -> String {
    let before_body = ast
        .child_by_field_name("body")
        .and_then(|body| text.get(ast.start_byte()..body.start_byte()))
        .unwrap_or_else(|| node_text(ast, text));
    before_body
        .lines()
        .take(6)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .chars()
        .take(480)
        .collect()
}

fn documentation(ast: AstNode<'_>, text: &str) -> Option<String> {
    if let Some(body) = ast.child_by_field_name("body")
        && let Some(expression) = body.named_child(0)
        && expression.kind() == "expression_statement"
        && let Some(string) = expression
            .named_child(0)
            .filter(|item| item.kind() == "string")
    {
        return Some(node_text(string, text).chars().take(1200).collect());
    }
    let mut previous = ast.prev_named_sibling();
    let mut comments = Vec::new();
    let mut until = ast.start_position().row;
    while let Some(comment) = previous.filter(|node| node.kind().ends_with("comment")) {
        if comment.end_position().row + 1 < until || comments.len() == 8 {
            break;
        }
        comments.push(node_text(comment, text));
        until = comment.start_position().row;
        previous = comment.prev_named_sibling();
    }
    comments.reverse();
    (!comments.is_empty()).then(|| comments.join("\n").chars().take(1200).collect())
}
