//! JVM, .NET, C 계열, SQL의 구문 차이를 공통 심볼과 관계로 변환한다.

use std::collections::HashMap;
use std::path::Path;

use tree_sitter::Node as Ast;

use crate::model::Node;
use crate::parser::{Syntax, field, node_text};

pub(crate) struct Declaration<'a> {
    pub name: &'a str,
    pub kind: &'static str,
    pub arity: Option<usize>,
    scope: Option<String>,
}

impl<'a> Declaration<'a> {
    pub fn new(name: &'a str, kind: &'static str) -> Self {
        Self {
            name,
            kind,
            arity: None,
            scope: None,
        }
    }

    pub fn qualified(&self, parent: Option<&str>) -> String {
        if self.kind == "package" {
            return normalize_name(self.name);
        }
        let name = if self.kind == "namespace" {
            normalize_name(self.name)
        } else {
            self.name.to_owned()
        };
        let scope = self.scope.as_deref().map(normalize_name);
        let parent = parent.filter(|parent| {
            scope
                .as_deref()
                .is_none_or(|scope| scope != *parent && !scope.starts_with(&format!("{parent}::")))
        });
        parent
            .into_iter()
            .chain(scope.as_deref())
            .chain(std::iter::once(&*name))
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("::")
    }
}

pub(crate) struct Relation {
    pub kind: &'static str,
    pub target: String,
    pub arity: Option<usize>,
    pub alias: Option<String>,
}

impl Relation {
    pub fn new(kind: &'static str, target: impl Into<String>) -> Self {
        Self {
            kind,
            target: target.into(),
            arity: None,
            alias: None,
        }
    }

    fn call(target: String, arity: Option<usize>) -> Self {
        Self {
            arity,
            ..Self::new("calls", target)
        }
    }
}

pub(crate) fn normalize_name(value: &str) -> String {
    let value = value
        .trim()
        .trim_start_matches("global::")
        .trim_start_matches("::");
    let mut name = String::new();
    let mut generic_depth = 0usize;
    for ch in value.chars() {
        match ch {
            '<' => generic_depth += 1,
            '>' => generic_depth = generic_depth.saturating_sub(1),
            '.' if generic_depth == 0 => name.push_str("::"),
            ch if generic_depth == 0 && !ch.is_whitespace() => name.push(ch),
            _ => {}
        }
    }
    name
}

pub(crate) fn index_hash(path: &str, hash: &str) -> String {
    let ext = Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if matches!(
        ext.as_str(),
        "java"
            | "cs"
            | "csx"
            | "c"
            | "cpp"
            | "cc"
            | "h"
            | "hxx"
            | "hh"
            | "hpp"
            | "cxx"
            | "c++"
            | "h++"
            | "sql"
    ) {
        format!("native1:{hash}")
    } else {
        hash.into()
    }
}

pub(crate) fn file_namespace(syntax: Syntax, root: Ast<'_>, text: &str) -> Option<String> {
    if syntax != Syntax::Java {
        return None;
    }
    children(root)
        .into_iter()
        .find(|node| node.kind() == "package_declaration")
        .and_then(java_package_name)
        .map(|node| normalize_name(node_text(node, text)))
}

pub(crate) fn advanced_language(language: Option<&str>) -> bool {
    matches!(language, Some("java" | "csharp" | "c" | "cpp" | "sql"))
}

fn java_package_name(node: Ast<'_>) -> Option<Ast<'_>> {
    children(node)
        .into_iter()
        .find(|child| matches!(child.kind(), "identifier" | "scoped_identifier"))
}

pub(crate) struct Extractor<'a> {
    syntax: Syntax,
    text: &'a str,
    bindings: HashMap<usize, HashMap<&'a str, String>>,
}

impl<'a> Extractor<'a> {
    pub fn new(syntax: Syntax, text: &'a str) -> Self {
        Self {
            syntax,
            text,
            bindings: HashMap::new(),
        }
    }

    pub fn declaration(&self, node: Ast<'_>, parent: &Node) -> Option<Declaration<'a>> {
        match self.syntax {
            Syntax::Java | Syntax::CSharp => self.managed_declaration(node),
            Syntax::C | Syntax::Cpp => self.c_declaration(node, parent),
            Syntax::Sql => self.sql_declaration(node),
            _ => None,
        }
    }

    fn managed_declaration(&self, node: Ast<'_>) -> Option<Declaration<'a>> {
        let kind = match node.kind() {
            "package_declaration" => "package",
            "namespace_declaration" | "file_scoped_namespace_declaration" => "namespace",
            "class_declaration" => "class",
            "interface_declaration" | "annotation_type_declaration" => "interface",
            "record_declaration" => "record",
            "struct_declaration" => "struct",
            "enum_declaration" => "enum",
            "enum_member_declaration" | "enum_constant" => "constant",
            "method_declaration" | "annotation_type_element_declaration" => "method",
            "constructor_declaration" | "compact_constructor_declaration" => "constructor",
            "local_function_statement" => "function",
            "property_declaration" => "property",
            "event_declaration" => "event",
            "delegate_declaration" => "delegate",
            "variable_declarator" if self.field_owner(node).is_some() => "field",
            _ => return None,
        };
        let name = if kind == "package" {
            node_text(java_package_name(node)?, self.text)
        } else {
            field(node, "name", self.text)?
        };
        let mut decl = Declaration::new(name, kind);
        decl.arity = if node.kind() == "compact_constructor_declaration" {
            ancestors(node)
                .find(|parent| parent.kind() == "record_declaration")
                .and_then(|parent| self.parameters(parent))
        } else {
            self.parameters(node)
        };
        Some(decl)
    }

    fn c_declaration(&self, node: Ast<'_>, parent: &Node) -> Option<Declaration<'a>> {
        let kind = match node.kind() {
            "namespace_definition" => "namespace",
            "class_specifier" if node.child_by_field_name("body").is_some() => "class",
            "struct_specifier" if node.child_by_field_name("body").is_some() => "struct",
            "union_specifier" if node.child_by_field_name("body").is_some() => "union",
            "enum_specifier" if node.child_by_field_name("body").is_some() => "enum",
            "enumerator" | "preproc_def" => "constant",
            "preproc_function_def" => "macro",
            "type_definition" | "alias_declaration" => "type",
            "function_definition"
                if matches!(parent.kind.as_str(), "class" | "struct" | "union") =>
            {
                "method"
            }
            "function_definition" => "function",
            "function_declarator"
                if node.parent().is_some_and(|parent| {
                    matches!(parent.kind(), "declaration" | "field_declaration")
                }) =>
            {
                "prototype"
            }
            _ => return None,
        };
        let mut arity = None;
        let mut scope = None;
        let name = if let Some(name) = field(node, "name", self.text) {
            name
        } else {
            let declarator = node.child_by_field_name("declarator")?;
            let (name, namespace, parameters) = self.declarator(declarator)?;
            scope = namespace.map(str::to_owned);
            arity = parameters;
            name
        };
        let kind = if kind == "function" && scope.is_some() && self.syntax == Syntax::Cpp {
            "function"
        } else {
            kind
        };
        Some(Declaration {
            name,
            kind,
            arity: arity.or_else(|| self.parameters(node)),
            scope,
        })
    }

    fn declarator<'tree>(
        &self,
        mut node: Ast<'tree>,
    ) -> Option<(&'a str, Option<&'a str>, Option<usize>)> {
        let mut arity = None;
        loop {
            if node.kind() == "qualified_identifier" {
                return Some((
                    field(node, "name", self.text)?.rsplit("::").next()?,
                    node_text(node, self.text)
                        .rsplit_once("::")
                        .map(|(scope, _)| scope),
                    arity,
                ));
            }
            if matches!(
                node.kind(),
                "identifier"
                    | "field_identifier"
                    | "type_identifier"
                    | "operator_name"
                    | "destructor_name"
            ) {
                return Some((node_text(node, self.text), None, arity));
            }
            arity = arity.or_else(|| self.parameters(node));
            node = node
                .child_by_field_name("declarator")
                .or_else(|| node.named_child(0))?;
        }
    }

    fn sql_declaration(&self, node: Ast<'_>) -> Option<Declaration<'a>> {
        let kind = match node.kind() {
            "create_table" => "table",
            "create_view" | "create_materialized_view" => "view",
            "create_function" => "function",
            "create_procedure" => "procedure",
            "column_definition" => "column",
            "create_schema" => "schema",
            "cte" => "query",
            "statement" => {
                let action = children(node).into_iter().find(|child| {
                    matches!(child.kind(), "select" | "insert" | "update" | "delete")
                })?;
                let name = match action.kind() {
                    "select" => "SELECT",
                    "insert" => "INSERT",
                    "update" => "UPDATE",
                    _ => "DELETE",
                };
                return Some(Declaration::new(name, "query"));
            }
            _ => return None,
        };
        if let Some(reference) =
            child_kind(node, "object_reference").filter(|_| !matches!(kind, "column" | "query"))
        {
            let name = field(reference, "name", self.text)?;
            let scope = field(reference, "schema", self.text);
            return Some(Declaration {
                name: unquote(name),
                kind,
                arity: None,
                scope: scope.map(|scope| unquote(scope).to_owned()),
            });
        }
        let name = field(node, "name", self.text)
            .or_else(|| child_kind(node, "identifier").map(|name| node_text(name, self.text)))?;
        Some(Declaration::new(unquote(name), kind))
    }

    fn parameters(&self, node: Ast<'_>) -> Option<usize> {
        let parameters = node.child_by_field_name("parameters")?;
        let children = children(parameters);
        let flexible = children.iter().any(|item| {
            matches!(
                item.kind(),
                "spread_parameter" | "optional_parameter_declaration" | "variadic_parameter"
            ) || (self.syntax == Syntax::CSharp
                && (node_text(*item, self.text)
                    .trim_start()
                    .starts_with("params ")
                    || has_token(*item, "=")))
        });
        if flexible || has_token(parameters, "...") {
            return None;
        }
        let count = children
            .iter()
            .filter(|item| {
                matches!(
                    item.kind(),
                    "parameter" | "formal_parameter" | "parameter_declaration"
                )
            })
            .count();
        if count == 1
            && children
                .iter()
                .any(|item| node_text(*item, self.text) == "void")
        {
            Some(0)
        } else {
            Some(count)
        }
    }

    pub fn observe(&mut self, node: Ast<'_>) {
        if !matches!(
            self.syntax,
            Syntax::Java | Syntax::CSharp | Syntax::C | Syntax::Cpp
        ) {
            return;
        }
        if matches!(
            node.kind(),
            "class_declaration"
                | "interface_declaration"
                | "record_declaration"
                | "struct_declaration"
                | "class_specifier"
                | "struct_specifier"
        ) && let Some(body) = node.child_by_field_name("body")
        {
            for field in children(body).into_iter().filter(|child| {
                matches!(child.kind(), "field_declaration" | "property_declaration")
            }) {
                self.bind(node.id(), field);
            }
        }
        if matches!(
            node.kind(),
            "formal_parameter"
                | "parameter"
                | "parameter_declaration"
                | "local_variable_declaration"
                | "variable_declaration"
                | "declaration"
        ) && let Some(scope) = ancestors(node).find(|parent| {
            matches!(
                parent.kind(),
                "block"
                    | "compound_statement"
                    | "constructor_body"
                    | "for_statement"
                    | "method_declaration"
                    | "function_definition"
                    | "constructor_declaration"
                    | "local_function_statement"
            )
        }) {
            self.bind(scope.id(), node);
        }
    }

    fn bind(&mut self, scope: usize, node: Ast<'_>) {
        let type_node = node.child_by_field_name("type").or_else(|| {
            child_kind(node, "variable_declaration")
                .and_then(|decl| decl.child_by_field_name("type"))
        });
        let Some(ty) = type_node.and_then(|node| self.type_name(node)) else {
            return;
        };
        let mut names = Vec::new();
        if let Some(name) = field(node, "name", self.text) {
            names.push(name);
        }
        for child in children(node) {
            if matches!(child.kind(), "variable_declarator" | "init_declarator") {
                if let Some(name) = field(child, "name", self.text)
                    .or_else(|| self.declarator(child).map(|(name, _, _)| name))
                {
                    names.push(name);
                }
            } else if child.kind() == "variable_declaration" {
                names.extend(
                    children(child)
                        .into_iter()
                        .filter_map(|child| field(child, "name", self.text)),
                );
            }
        }
        if names.is_empty()
            && let Some(declarator) = node.child_by_field_name("declarator")
            && let Some((name, _, _)) = self.declarator(declarator)
        {
            names.push(name);
        }
        for name in names {
            self.bindings
                .entry(scope)
                .or_default()
                .insert(name, ty.clone());
        }
    }

    fn field_owner<'tree>(&self, node: Ast<'tree>) -> Option<Ast<'tree>> {
        let parent = node.parent()?;
        let declaration = if parent.kind() == "variable_declaration" {
            parent.parent()?
        } else {
            parent
        };
        matches!(
            declaration.kind(),
            "field_declaration" | "constant_declaration" | "event_field_declaration"
        )
        .then_some(declaration)
    }

    fn type_name(&self, node: Ast<'_>) -> Option<String> {
        let name = node_text(node, self.text);
        if !matches!(
            node.kind(),
            "identifier"
                | "type_identifier"
                | "scoped_type_identifier"
                | "scoped_identifier"
                | "generic_type"
                | "qualified_name"
                | "alias_qualified_name"
                | "generic_name"
                | "qualified_identifier"
                | "template_type"
                | "nullable_type"
                | "array_type"
        ) {
            return None;
        }
        let name = normalize_name(name)
            .trim_end_matches(['?', '[', ']'])
            .to_owned();
        (!name.is_empty() && name != "var" && name != "dynamic").then_some(name)
    }

    fn receiver(&self, node: Ast<'_>, receiver: Ast<'_>, owner: &Node) -> Option<String> {
        let value = node_text(receiver, self.text);
        if value == "this" {
            return owner
                .qualified_name
                .as_deref()
                .and_then(|name| name.rsplit_once("::"))
                .map(|(name, _)| name.to_owned());
        }
        if matches!(value, "super" | "base") {
            return None;
        }
        if matches!(
            receiver.kind(),
            "object_creation_expression" | "new_expression"
        ) {
            return receiver
                .child_by_field_name("type")
                .and_then(|ty| self.type_name(ty));
        }
        if receiver.kind() == "identifier" {
            for scope in ancestors(node) {
                if let Some(ty) = self
                    .bindings
                    .get(&scope.id())
                    .and_then(|scope| scope.get(value))
                {
                    return Some(ty.clone());
                }
            }
        }
        matches!(
            receiver.kind(),
            "identifier"
                | "scoped_identifier"
                | "qualified_name"
                | "alias_qualified_name"
                | "qualified_identifier"
                | "member_access_expression"
                | "field_access"
                | "namespace_identifier"
                | "type_identifier"
                | "generic_name"
        )
        .then(|| normalize_name(value))
    }

    pub fn relations(&self, node: Ast<'_>, owner: &Node) -> Vec<Relation> {
        match self.syntax {
            Syntax::Java | Syntax::CSharp => self.managed_relations(node, owner),
            Syntax::C | Syntax::Cpp => self.c_relations(node, owner),
            Syntax::Sql => self.sql_relations(node),
            _ => Vec::new(),
        }
    }

    fn managed_relations(&self, node: Ast<'_>, owner: &Node) -> Vec<Relation> {
        let relation = match node.kind() {
            "import_declaration" => {
                let raw = node_text(node, self.text)
                    .trim()
                    .strip_prefix("import")
                    .unwrap_or_default()
                    .trim()
                    .trim_end_matches(';');
                Relation::new("imports", raw)
            }
            "using_directive" => {
                let alias = field(node, "name", self.text);
                let item = children(node).into_iter().rev().find(|part| {
                    matches!(
                        part.kind(),
                        "identifier" | "qualified_name" | "alias_qualified_name" | "generic_name"
                    )
                });
                let Some(item) = item else {
                    return Vec::new();
                };
                let prefix = if has_token(node, "static") {
                    "static "
                } else {
                    ""
                };
                Relation {
                    alias: alias.map(str::to_owned),
                    ..Relation::new("imports", format!("{prefix}{}", node_text(item, self.text)))
                }
            }
            "method_invocation" => {
                let Some(name) = field(node, "name", self.text) else {
                    return Vec::new();
                };
                let target = if let Some(receiver) = node.child_by_field_name("object") {
                    match self.receiver(node, receiver, owner) {
                        Some(receiver) => format!("{receiver}::{name}"),
                        None => format!("{}::{name}", node_text(receiver, self.text)),
                    }
                } else {
                    name.into()
                };
                Relation::call(target, argument_count(node))
            }
            "invocation_expression" => {
                let Some(function) = node.child_by_field_name("function") else {
                    return Vec::new();
                };
                let target = if function.kind() == "member_access_expression" {
                    let name = function
                        .child_by_field_name("name")
                        .map(|name| self.call_name(name))
                        .unwrap_or_default();
                    let receiver = function.child_by_field_name("expression");
                    let qualifier =
                        receiver.and_then(|receiver| self.receiver(node, receiver, owner));
                    format!(
                        "{}::{name}",
                        qualifier
                            .as_deref()
                            .or_else(|| receiver.map(|node| node_text(node, self.text)))
                            .unwrap_or("?")
                    )
                } else {
                    self.call_name(function)
                };
                Relation::call(target, argument_count(node))
            }
            "object_creation_expression" => {
                let Some(ty) = node
                    .child_by_field_name("type")
                    .and_then(|ty| self.type_name(ty))
                else {
                    return Vec::new();
                };
                Relation::call(format!("{ty}::new"), argument_count(node))
            }
            "superclass" | "super_interfaces" | "extends_interfaces" | "base_list" => {
                let kind = match node.kind() {
                    "super_interfaces" => "implements",
                    "base_list" => "base_type",
                    _ => "extends",
                };
                return children(node)
                    .into_iter()
                    .flat_map(|child| {
                        if child.kind() == "type_list" {
                            children(child)
                        } else {
                            vec![child]
                        }
                    })
                    .filter_map(|child| self.type_name(child).map(|ty| Relation::new(kind, ty)))
                    .collect();
            }
            "field_declaration"
            | "variable_declaration"
            | "local_variable_declaration"
            | "method_declaration"
            | "parameter"
            | "formal_parameter"
            | "property_declaration" => {
                let Some(ty) = node
                    .child_by_field_name("type")
                    .or_else(|| node.child_by_field_name("returns"))
                    .and_then(|ty| self.type_name(ty))
                else {
                    return Vec::new();
                };
                Relation::new("depends_on", ty)
            }
            _ => return Vec::new(),
        };
        vec![relation]
    }

    fn call_name(&self, node: Ast<'_>) -> String {
        normalize_name(node_text(node, self.text))
    }

    fn c_relations(&self, node: Ast<'_>, owner: &Node) -> Vec<Relation> {
        match node.kind() {
            "preproc_include" => node
                .child_by_field_name("path")
                .map(|part| Relation::new("imports", node_text(part, self.text)))
                .into_iter()
                .collect(),
            "call_expression" => {
                let Some(function) = node.child_by_field_name("function") else {
                    return Vec::new();
                };
                let target = if function.kind() == "field_expression" {
                    let name = field(function, "field", self.text).unwrap_or_default();
                    let receiver = function.child_by_field_name("argument");
                    let qualifier =
                        receiver.and_then(|receiver| self.receiver(node, receiver, owner));
                    format!(
                        "{}::{name}",
                        qualifier
                            .as_deref()
                            .or_else(|| receiver.map(|node| node_text(node, self.text)))
                            .unwrap_or("?")
                    )
                } else {
                    self.call_name(function)
                };
                vec![Relation::call(target, argument_count(node))]
            }
            "base_class_clause" => children(node)
                .into_iter()
                .filter_map(|child| self.type_name(child))
                .map(|ty| Relation::new("extends", ty))
                .collect(),
            "new_expression" => node
                .child_by_field_name("type")
                .and_then(|ty| self.type_name(ty))
                .map(|ty| Relation::call(format!("{ty}::new"), argument_count(node)))
                .into_iter()
                .collect(),
            "field_declaration" | "declaration" | "parameter_declaration" => node
                .child_by_field_name("type")
                .and_then(|ty| self.type_name(ty))
                .map(|ty| Relation::new("depends_on", ty))
                .into_iter()
                .collect(),
            _ => Vec::new(),
        }
    }

    fn sql_relations(&self, node: Ast<'_>) -> Vec<Relation> {
        let object = match node.kind() {
            "from" | "relation" | "insert" | "alter_table" | "drop_table" => {
                child_kind(node, "object_reference")
            }
            "column_definition" => children(node)
                .windows(2)
                .find(|pair| {
                    pair[0].kind() == "keyword_references" && pair[1].kind() == "object_reference"
                })
                .map(|pair| pair[1]),
            "invocation" => child_kind(node, "object_reference"),
            _ => None,
        };
        let Some(object) = object else {
            return Vec::new();
        };
        let Some(name) = field(object, "name", self.text) else {
            return Vec::new();
        };
        let scope = field(object, "schema", self.text);
        let name = scope.map_or_else(
            || unquote(name).to_owned(),
            |scope| format!("{}::{}", unquote(scope), unquote(name)),
        );
        let kind = match node.kind() {
            "insert" => "writes",
            "alter_table" | "drop_table" => "modifies",
            "column_definition" => "references",
            "invocation" => "calls",
            _ if node
                .parent()
                .is_some_and(|parent| parent.kind() == "update") =>
            {
                "writes"
            }
            _ if node
                .parent()
                .filter(|parent| parent.kind() == "statement")
                .or_else(|| {
                    node.parent()
                        .filter(|parent| parent.kind() == "from")
                        .and_then(|from| from.parent())
                })
                .is_some_and(|statement| {
                    statement.kind() == "statement" && child_kind(statement, "delete").is_some()
                }) =>
            {
                "writes"
            }
            _ => "reads",
        };
        vec![Relation::new(kind, name)]
    }
}

fn argument_count(node: Ast<'_>) -> Option<usize> {
    Some(
        children(node.child_by_field_name("arguments")?)
            .iter()
            .filter(|node| !node.kind().ends_with("comment"))
            .count(),
    )
}

fn children(node: Ast<'_>) -> Vec<Ast<'_>> {
    node.named_children(&mut node.walk()).collect()
}

fn child_kind<'tree>(node: Ast<'tree>, kind: &str) -> Option<Ast<'tree>> {
    node.named_children(&mut node.walk())
        .find(|child| child.kind() == kind)
}

fn ancestors(node: Ast<'_>) -> impl Iterator<Item = Ast<'_>> {
    std::iter::successors(node.parent(), |node| node.parent())
}

fn has_token(node: Ast<'_>, token: &str) -> bool {
    node.children(&mut node.walk())
        .any(|child| child.kind() == token)
}

fn unquote(name: &str) -> &str {
    name.trim_matches(['"', '`', '[', ']'])
}
