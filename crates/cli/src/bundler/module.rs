use super::{ascii_json, identifier};
use oxc_allocator::{Allocator, ArenaVec, TakeIn};
use oxc_ast::{ast::*, builder::AstBuilder};
use oxc_ast_visit::{Visit, VisitMut, walk, walk_mut};
use oxc_span::Span;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Module {
  pub(super) code: String,
  pub(super) deps: Vec<usize>,
  pub(super) imports: Vec<Import>,
  pub(super) exports: Vec<(String, Export)>,
  pub(super) stars: Vec<usize>,
  pub(super) live: BTreeSet<String>,
  pub(super) imported: Vec<usize>,
  pub(super) required: Vec<usize>,
  pub(super) defers: Vec<usize>,
  pub(super) file: Option<String>,
  pub(super) resolved: serde_json::Map<String, Value>,
  pub(super) map: Option<Value>,
  pub(super) url: Option<String>,
  pub(super) commonjs: bool,
  // A default import of CommonJS with `__esModule` gets `exports.default`, like Vite. Node.js gives `exports`.
  pub(super) interop: bool,
  pub(super) linked: bool,
  pub(super) preload: bool,
  pub(super) pure: bool,
  pub(super) builtin: bool,
  pub(super) asynchronous: u8,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct Import {
  pub(super) dep: usize,
  pub(super) local: Option<String>,
  pub(super) name: String,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) enum Export {
  Local(String),
  Reexport(usize, String),
}

impl Export {
  pub(super) fn code(&self) -> String {
    match self {
      Export::Local(name) => name.clone(),
      Export::Reexport(dep, name) => namespace_access(*dep, name),
    }
  }
}

impl Import {
  pub(super) fn json(&self) -> Value {
    json!({"id": self.dep, "local": self.local, "name": self.name})
  }
}

impl Module {
  // With `function`, the line has the module function, not its source: the CSP of a guest page can block `eval`.
  // Keep the function the same as in `define` of modules.js.
  pub(super) fn line(&self, id: usize, function: bool) -> String {
    let mut module = json!({
        "id": id,
        "deps": self.deps,
        "code": self.code,
        "imports": self.imports.iter().map(Import::json).collect::<Vec<_>>(),
        "exports": self.exports.iter().map(|(name, export)| json!({"name": name, "value": export.code()})).collect::<Vec<_>>(),
        "stars": self.stars,
        "commonjs": self.commonjs,
        "linked": self.linked,
        "async": self.asynchronous,
    });
    if self.preload {
      module["preload"] = true.into();
    }
    if self.interop {
      module["interop"] = true.into();
    }
    if !self.defers.is_empty() {
      module["defers"] = json!(self.defers);
    }
    if let Some(file) = &self.file {
      module["file"] = file.as_str().into();
    }
    if !self.resolved.is_empty() {
      module["resolved"] = self.resolved.clone().into();
    }
    if let Some(map) = &self.map {
      module["map"] = map.clone();
    }
    if let Some(url) = &self.url {
      module["url"] = url.as_str().into();
    }
    if !function {
      return format!("$omappDefine({});\n", ascii_json(&module));
    }
    let code = &self.code;
    let factory = if self.commonjs {
      format!(
        "function(exports,require,module,__filename,__dirname,$omappRequire,$omappImport){{\n{code}\n}}"
      )
    } else {
      let exports = self
        .exports
        .iter()
        .map(|(name, export)| {
          format!(
            "[{}]:{{enumerable:true,get:()=>({})}}",
            json!(name),
            export.code()
          )
        })
        .collect::<Vec<_>>()
        .join(",");
      let mut params = String::new();
      if self.linked {
        params.push_str(",$omappImport,$omappRequire");
        for dep in &self.deps {
          params.push_str(&format!(",$omappN{dep}"));
        }
      }
      let asynchronous = if self.asynchronous == 2 { "async " } else { "" };
      let body = format!(
        "{asynchronous}function*($omappOut,$omappBind{params}){{'use strict';$omappBind($omappOut,{{{exports}}});yield;\n{code}\n}}"
      );
      if self.linked {
        body
      } else {
        format!("function($omappScope){{with($omappScope){{return({body})}}}}")
      }
    };
    for key in ["code", "exports", "map"] {
      module.as_object_mut().unwrap().remove(key);
    }
    let line = ascii_json(&module);
    format!(
      "$omappDefine({},\"factory\":{factory}}});\n",
      &line[..line.len() - 1]
    )
  }
}

pub(super) fn namespace_id(name: &str) -> Option<usize> {
  name.strip_prefix("$omappN")?.parse().ok()
}

pub(super) fn commonjs_id(name: &str) -> Option<usize> {
  name.strip_prefix("$omappC")?.parse().ok()
}

// `(0, read)` keeps `this` undefined when an imported function is called.
pub(super) fn unbound<'a>(
  ast: &AstBuilder<'a>,
  span: Span,
  read: Expression<'a>,
) -> Expression<'a> {
  let zero = Expression::new_numeric_literal(span, 0., None, ast);
  Expression::new_sequence_expression(span, ArenaVec::from_array_in([zero, read], ast), ast)
}

fn namespace_access(dep: usize, name: &str) -> String {
  match name {
    "*" => format!("$omappN{dep}"),
    _ if identifier(name) => format!("$omappN{dep}.{name}"),
    _ => format!("$omappN{dep}[{}]", json!(name)),
  }
}

pub(super) fn namespace_read<'a>(
  ast: &AstBuilder<'a>,
  allocator: &'a Allocator,
  span: Span,
  dep: usize,
  name: &str,
) -> Expression<'a> {
  let namespace =
    Expression::new_identifier(span, allocator.alloc_str(&format!("$omappN{dep}")), ast);
  if name == "*" {
    return namespace;
  }
  let property = allocator.alloc_str(name);
  if !identifier(name) {
    Expression::new_computed_member_expression(
      span,
      namespace,
      Expression::new_string_literal(span, property, None, ast),
      false,
      ast,
    )
  } else {
    Expression::new_static_member_expression(
      span,
      namespace,
      IdentifierName::new(span, property, ast),
      false,
      ast,
    )
  }
}

// Reads an export of a CommonJS module from its `exports`, so it is live and needs no proxy of the namespace.
// `$omappC` is `exports` in a flat module, which runs after its imports, and else the module record.
pub(super) fn commonjs_read<'a>(
  ast: &AstBuilder<'a>,
  allocator: &'a Allocator,
  span: Span,
  dep: usize,
  name: &str,
  flat: bool,
  interop: bool,
) -> Expression<'a> {
  let exports = || {
    let mut read =
      Expression::new_identifier(span, allocator.alloc_str(&format!("$omappC{dep}")), ast);
    for name in ["commonjs", "exports"].into_iter().filter(|_| !flat) {
      let name = IdentifierName::new(span, name, ast);
      read = Expression::new_static_member_expression(span, read, name, false, ast);
    }
    read
  };
  // `exports` can be null.
  let member = |name: &str| {
    let property = allocator.alloc_str(name);
    let read = if identifier(name) {
      let name = IdentifierName::new(span, property, ast);
      ChainElement::new_static_member_expression(span, exports(), name, true, ast)
    } else {
      let name = Expression::new_string_literal(span, property, None, ast);
      ChainElement::new_computed_member_expression(span, exports(), name, true, ast)
    };
    Expression::new_chain_expression(span, read, ast)
  };
  match name {
    "default" if interop => Expression::new_conditional_expression(
      span,
      member("__esModule"),
      member("default"),
      exports(),
      ast,
    ),
    "default" | "module.exports" => exports(),
    _ => member(name),
  }
}

pub(super) struct Imports<'a, 'b> {
  pub(super) ast: AstBuilder<'a>,
  pub(super) allocator: &'a Allocator,
  pub(super) scoping: &'b oxc_semantic::Scoping,
  pub(super) bindings: &'b HashMap<oxc_semantic::SymbolId, (usize, String)>,
}

impl<'a> Imports<'a, '_> {
  fn binding(&self, ident: &IdentifierReference<'a>) -> Option<&(usize, String)> {
    let reference = ident.reference_id.get()?;
    self
      .bindings
      .get(&self.scoping.get_reference(reference).symbol_id()?)
  }

  // A callee in parentheses gets no `this` either.
  fn callee(&self, expression: &mut Expression<'a>) {
    let expression = expression.without_parentheses_mut();
    if let Expression::Identifier(ident) = expression
      && let Some((dep, name)) = self.binding(ident).filter(|(_, name)| name != "*").cloned()
    {
      let span = ident.span;
      let read = namespace_read(&self.ast, self.allocator, span, dep, &name);
      *expression = unbound(&self.ast, span, read);
    }
  }
}

impl<'a> VisitMut<'a> for Imports<'a, '_> {
  fn visit_expression(&mut self, expression: &mut Expression<'a>) {
    if let Expression::Identifier(ident) = expression
      && let Some((dep, name)) = self.binding(ident).cloned()
    {
      *expression = namespace_read(&self.ast, self.allocator, ident.span, dep, &name);
      return;
    }
    walk_mut::walk_expression(self, expression);
  }

  fn visit_call_expression(&mut self, call: &mut CallExpression<'a>) {
    self.callee(&mut call.callee);
    walk_mut::walk_call_expression(self, call);
  }

  fn visit_tagged_template_expression(&mut self, tagged: &mut TaggedTemplateExpression<'a>) {
    self.callee(&mut tagged.tag);
    walk_mut::walk_tagged_template_expression(self, tagged);
  }

  fn visit_object_property(&mut self, property: &mut ObjectProperty<'a>) {
    if let Expression::Identifier(ident) = &property.value
      && self.binding(ident).is_some()
    {
      property.shorthand = false;
    }
    walk_mut::walk_object_property(self, property);
  }
}

// The top-level `await` kind (1 await, 2 `for await` or `await using`), and the place of the first top-level `return`.
pub(super) struct TopLevelAwait(pub(super) u8, pub(super) Option<u32>);

impl<'a> Visit<'a> for TopLevelAwait {
  fn visit_function(&mut self, _: &Function<'a>, _: oxc_semantic::ScopeFlags) {}
  fn visit_arrow_function_expression(&mut self, _: &ArrowFunctionExpression<'a>) {}
  // The base and the computed keys of a class run in the scope around it.
  fn visit_class(&mut self, class: &Class<'a>) {
    if let Some(heritage) = &class.heritage {
      self.visit_expression(&heritage.expression);
    }
    for key in class
      .body
      .body
      .iter()
      .filter_map(ClassElement::property_key)
    {
      self.visit_property_key(key);
    }
  }
  fn visit_await_expression(&mut self, expression: &AwaitExpression<'a>) {
    self.0 = self.0.max(1);
    walk::walk_await_expression(self, expression);
  }
  fn visit_return_statement(&mut self, statement: &ReturnStatement<'a>) {
    self.1.get_or_insert(statement.span.start);
    walk::walk_return_statement(self, statement);
  }
  fn visit_for_of_statement(&mut self, statement: &ForOfStatement<'a>) {
    if statement.r#await {
      self.0 = 2;
    }
    walk::walk_for_of_statement(self, statement);
  }
  fn visit_variable_declaration(&mut self, declaration: &VariableDeclaration<'a>) {
    if declaration.kind == VariableDeclarationKind::AwaitUsing {
      self.0 = 2;
    }
    walk::walk_variable_declaration(self, declaration);
  }
}

pub(super) struct Awaits<'a>(pub(super) AstBuilder<'a>);

impl<'a> VisitMut<'a> for Awaits<'a> {
  fn visit_function(&mut self, _: &mut Function<'a>, _: oxc_semantic::ScopeFlags) {}
  fn visit_arrow_function_expression(&mut self, _: &mut ArrowFunctionExpression<'a>) {}
  fn visit_class(&mut self, class: &mut Class<'a>) {
    if let Some(heritage) = &mut class.heritage {
      self.visit_expression(&mut heritage.expression);
    }
    for element in &mut class.body.body {
      match element {
        ClassElement::MethodDefinition(method) => self.visit_property_key(&mut method.key),
        ClassElement::PropertyDefinition(property) => self.visit_property_key(&mut property.key),
        ClassElement::AccessorProperty(property) => self.visit_property_key(&mut property.key),
        _ => {}
      }
    }
  }
  fn visit_expression(&mut self, expression: &mut Expression<'a>) {
    if let Expression::AwaitExpression(node) = expression {
      let argument = node.argument.take_in(&self.0);
      *expression = Expression::new_yield_expression(node.span, false, Some(argument), &self.0);
    }
    walk_mut::walk_expression(self, expression);
  }
}

// Imports need live reads for bindings that functions, methods, accessors or instance fields can write after
// module evaluation.
pub(super) struct Writes<'b> {
  pub(super) scoping: &'b oxc_semantic::Scoping,
  pub(super) late: bool,
  pub(super) live: BTreeSet<String>,
}

impl Writes<'_> {
  fn later(&mut self, late: bool, visit: impl FnOnce(&mut Self)) {
    let outer = self.late;
    self.late |= late;
    visit(self);
    self.late = outer;
  }
}

impl<'a> Visit<'a> for Writes<'_> {
  fn visit_function(&mut self, function: &Function<'a>, flags: oxc_semantic::ScopeFlags) {
    self.later(true, |this| walk::walk_function(this, function, flags));
  }

  fn visit_arrow_function_expression(&mut self, arrow: &ArrowFunctionExpression<'a>) {
    self.later(true, |this| {
      walk::walk_arrow_function_expression(this, arrow)
    });
  }

  fn visit_class_element(&mut self, element: &ClassElement<'a>) {
    // oxc gives field initializers no scope, so only the AST tells an instance field from a static one.
    let late = match element {
      ClassElement::StaticBlock(_) => false,
      ClassElement::PropertyDefinition(property) => !property.r#static,
      ClassElement::AccessorProperty(property) => !property.r#static,
      _ => true,
    };
    match element {
      ClassElement::PropertyDefinition(property) => {
        self.visit_decorators(&property.decorators);
        self.visit_property_key(&property.key);
        if let Some(value) = &property.value {
          self.later(late, |this| this.visit_expression(value));
        }
      }
      ClassElement::AccessorProperty(property) => {
        self.visit_decorators(&property.decorators);
        self.visit_property_key(&property.key);
        if let Some(value) = &property.value {
          self.later(late, |this| this.visit_expression(value));
        }
      }
      ClassElement::MethodDefinition(method) => {
        self.visit_decorators(&method.decorators);
        self.visit_property_key(&method.key);
        self.later(true, |this| {
          this.visit_function(&method.value, oxc_semantic::ScopeFlags::Function)
        });
      }
      element => self.later(late, |this| walk::walk_class_element(this, element)),
    }
  }

  fn visit_identifier_reference(&mut self, ident: &IdentifierReference<'a>) {
    if let Some(reference) = ident.reference_id.get()
      && let reference = self.scoping.get_reference(reference)
      && reference.is_write()
      && let Some(symbol) = reference.symbol_id()
      && self.scoping.symbol_scope_id(symbol) == self.scoping.root_scope_id()
      && (self.late
        || self
          .scoping
          .scope_ancestors(reference.scope_id())
          .any(|scope| {
            let flags = self.scoping.scope_flags(scope);
            flags.is_function() || flags.is_arrow()
          }))
    {
      self
        .live
        .insert(self.scoping.symbol_name(symbol).to_owned());
    }
  }
}
