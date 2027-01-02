//! What the first pass over the sources learns: what the functions call their parameters, and the texts of constants. A
//! literal handed to a parameter called `label` is a name, and one handed to `why` is a message.

use std::collections::HashMap;

use syn::visit::{self, Visit};
use syn::{Expr, FnArg, ImplItemFn, Item, ItemConst, ItemFn, ItemImpl, Lit, Pat, Signature, Type};

use quote::ToTokens;

/// What a text is for, by where it stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    /// Nothing says it: it counts when it reads as a sentence.
    #[default]
    Unsaid,
    /// A name out of a table: a label, a title, a help text.
    Name,
    /// A finished message.
    Message,
    /// Pairs of a value and its name.
    Choices,
    /// Never shown, or not a text of ours.
    Never,
}

/// The role of a parameter or a field called `name`.
pub fn role_of(name: &str) -> Role {
    match name.trim_start_matches('_') {
        "label" | "title" | "what" | "heading" | "help" | "purpose" | "description" | "tooltip" | "tip" | "caption" | "summary" | "group" | "doc"
        | "english" => Role::Name,
        "message" | "why" | "reason" | "problem" | "error" | "note" | "notice" | "said" | "detail" | "msg" => Role::Message,
        "choices" => Role::Choices,
        "params" | "id" | "key" | "command" | "shortcut" | "menu" | "path" | "icon" => Role::Never,
        _ => Role::Unsaid,
    }
}

/// A function's parameters after `self`.
#[derive(Clone, Debug)]
struct Taken {
    owner: Option<String>,
    roles: Vec<Role>,
    /// Which of them are a `Label`.
    labels: Vec<bool>,
}

#[derive(Debug, Default)]
pub struct Known {
    functions: HashMap<String, Vec<Taken>>,
    /// The text of each constant, by the crate and its name; `None` where two differ.
    consts: HashMap<(String, String), Option<String>>,
}

impl Known {
    /// Reads `file` of the crate `krate`.
    pub fn read(&mut self, krate: &str, file: &syn::File) {
        let mut reader = Reader { known: self, krate, owner: None };
        reader.visit_file(file);
    }

    pub fn merge(&mut self, other: Known) {
        for (name, mut taken) in other.functions {
            self.functions.entry(name).or_default().append(&mut taken);
        }
        for (name, text) in other.consts {
            self.keep(name, text);
        }
    }

    fn keep(&mut self, name: (String, String), text: Option<String>) {
        self.consts.entry(name).and_modify(|kept| *kept = kept.take().filter(|kept| Some(kept) == text.as_ref())).or_insert(text);
    }

    /// The text of the constant `name` of `krate`.
    pub fn text(&self, krate: &str, name: &str) -> Option<String> {
        self.consts.get(&(krate.to_owned(), name.to_owned())).cloned().flatten()
    }

    /// What the arguments of a call of `name` with `count` arguments are, by what its parameters are called. Functions of
    /// one name in several places count together, where most agree; those of the type `owner` come first.
    pub fn arguments(&self, owner: Option<&str>, name: &str, count: usize) -> Vec<Role> {
        let fitting: Vec<&Taken> = self.functions.get(name).into_iter().flatten().filter(|taken| taken.roles.len() == count).collect();
        let of_owner: Vec<&Taken> = fitting.iter().copied().filter(|taken| owner.is_some() && taken.owner.as_deref() == owner).collect();
        let fitting = if of_owner.is_empty() { fitting } else { of_owner };
        let agreed = |at: usize| {
            // A row too many for a function of the same name costs less than a missing one.
            if fitting.iter().any(|taken| taken.labels.get(at) == Some(&true)) {
                return Some(Role::Name);
            }
            let roles: Vec<Role> = fitting.iter().filter_map(|taken| taken.roles.get(at).copied()).collect();
            let first = roles.iter().copied().find(|role| *role != Role::Unsaid)?;
            (roles.iter().filter(|role| **role == first).count() * 2 > roles.len()).then_some(first)
        };
        (0..count).map(|at| agreed(at).unwrap_or_default()).collect()
    }
}

struct Reader<'a> {
    known: &'a mut Known,
    krate: &'a str,
    owner: Option<String>,
}

impl Reader<'_> {
    fn function(&mut self, signature: &Signature) {
        let roles = signature.inputs.iter().filter_map(|input| {
            let FnArg::Typed(arg) = input else { return None };
            let Pat::Ident(name) = &*arg.pat else { return Some(Role::Unsaid) };
            // A literal given to one is looked up, whatever it is called (`glyphcraft_kit::tongue::Label`).
            if takes_label(&arg.ty) {
                return Some(Role::Name);
            }
            let role = role_of(&name.ident.to_string());
            Some(if role == Role::Never || holds_text(&arg.ty) { role } else { Role::Unsaid })
        });
        let labels = signature.inputs.iter().filter_map(|input| if let FnArg::Typed(arg) = input { Some(takes_label(&arg.ty)) } else { None });
        let taken = Taken { owner: self.owner.clone(), roles: roles.collect(), labels: labels.collect() };
        self.known.functions.entry(signature.ident.to_string()).or_default().push(taken);
    }
}

/// Whether `ty` is a `Label`, or something one is made of.
fn takes_label(ty: &Type) -> bool {
    ty.to_token_stream().to_string().split(|c: char| !c.is_alphanumeric()).any(|part| part == "Label")
}

/// Whether a value of `ty` can be a text.
fn holds_text(ty: &Type) -> bool {
    let ty = ty.to_token_stream().to_string();
    ["str", "String", "Cow", "Label", "Into", "ToString", "Display"]
        .iter()
        .any(|word| ty.split(|c: char| !c.is_alphanumeric()).any(|part| part == *word))
}

impl<'ast> Visit<'ast> for Reader<'_> {
    fn visit_item(&mut self, item: &'ast Item) {
        if !is_test(item_attributes(item)) {
            visit::visit_item(self, item);
        }
    }

    fn visit_item_fn(&mut self, item: &'ast ItemFn) {
        self.function(&item.sig);
        visit::visit_item_fn(self, item);
    }

    fn visit_item_impl(&mut self, item: &'ast ItemImpl) {
        let before = std::mem::replace(&mut self.owner, type_name(&item.self_ty));
        visit::visit_item_impl(self, item);
        self.owner = before;
    }

    fn visit_impl_item_fn(&mut self, item: &'ast ImplItemFn) {
        self.function(&item.sig);
        visit::visit_impl_item_fn(self, item);
    }

    fn visit_item_const(&mut self, item: &'ast ItemConst) {
        let text = match &*item.expr {
            Expr::Lit(lit) => match &lit.lit {
                Lit::Str(s) => Some(s.value()),
                _ => None,
            },
            _ => None,
        };
        self.known.keep((self.krate.to_owned(), item.ident.to_string()), text);
    }
}

/// The name of `ty` without its module and parameters.
pub fn type_name(ty: &Type) -> Option<String> {
    match ty {
        Type::Path(path) => path.path.segments.last().map(|s| s.ident.to_string()),
        Type::Reference(inner) => type_name(&inner.elem),
        _ => None,
    }
}

/// Whether the attributes keep an item out of the app.
pub fn is_test(attributes: &[syn::Attribute]) -> bool {
    attributes.iter().any(|a| {
        if a.path().is_ident("test") {
            return true;
        }
        let of = a.meta.to_token_stream().to_string().replace(' ', "");
        a.path().is_ident("cfg") && of.contains("test") && !of.contains("not(test)")
    })
}

pub fn item_attributes(item: &Item) -> &[syn::Attribute] {
    match item {
        Item::Const(i) => &i.attrs,
        Item::Enum(i) => &i.attrs,
        Item::Fn(i) => &i.attrs,
        Item::Impl(i) => &i.attrs,
        Item::Macro(i) => &i.attrs,
        Item::Mod(i) => &i.attrs,
        Item::Static(i) => &i.attrs,
        Item::Struct(i) => &i.attrs,
        Item::Trait(i) => &i.attrs,
        Item::Type(i) => &i.attrs,
        Item::Use(i) => &i.attrs,
        _ => &[],
    }
}
