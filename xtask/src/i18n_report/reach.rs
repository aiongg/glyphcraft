//! Which items of the window's crate the window with places can show: a walk from everything outside `shell/` and
//! `panels/` along the names the code uses. Where a name cannot be followed, or a type's methods are not told apart, the
//! walk goes too far rather than too short, so that no text of the new window is marked as one of the old.

use std::collections::{HashMap, HashSet};

use proc_macro2::{TokenStream, TokenTree};
use syn::visit::{self, Visit};
use syn::{Arm, Item, Macro, Pat, UseTree};

use super::known::{is_test, item_attributes, type_name};

type Path = Vec<String>;

/// The function that draws the window with panels: the walk does not go through it.
const OLD_WINDOW: (&str, &str) = ("shell", "show");

/// The enum of the panels. A panel's view counts as reached only where the new window names the panel.
const PANELS: &str = "PanelId";

/// The names a part of a module uses.
#[derive(Debug, Default)]
struct Uses {
    paths: Vec<Path>,
    /// By the panel, what the arm of a `match` for it uses.
    panels: Vec<(String, Vec<Path>)>,
}

/// A module of the window's crate.
#[derive(Debug, Default)]
pub struct Module {
    path: Path,
    imports: HashMap<String, Path>,
    globs: Vec<Path>,
    items: HashMap<String, Uses>,
    /// The type of each `impl`, as it is written, and what the block uses.
    impls: Vec<(String, Uses)>,
}

/// The path of the module in `file`, given below the crate's `src`: `places/edit/mod.rs` is `places::edit`.
pub fn module_path(file: &str) -> Path {
    let file = file.trim_end_matches(".rs");
    let file = file.strip_suffix("/mod").unwrap_or(file);
    if file == "lib" { Vec::new() } else { file.split('/').map(str::to_owned).collect() }
}

/// Reads the names the module `path` uses.
pub fn read(path: Path, file: &syn::File) -> Module {
    let mut module = Module { path, ..Module::default() };
    items(&file.items, &mut module);
    module
}

fn items(list: &[Item], module: &mut Module) {
    for item in list.iter().filter(|item| !is_test(item_attributes(item))) {
        let name = match item {
            Item::Use(u) => {
                imports(&u.tree, Vec::new(), module);
                continue;
            }
            Item::Impl(i) => {
                if let Some(name) = type_name(&i.self_ty) {
                    let uses = uses(item);
                    module.impls.push((name, uses));
                }
                continue;
            }
            // What stands in the file itself counts as the module's.
            Item::Mod(m) => {
                if let Some((_, inner)) = &m.content {
                    items(inner, module);
                }
                continue;
            }
            Item::Const(i) => i.ident.to_string(),
            Item::Enum(i) => i.ident.to_string(),
            Item::Fn(i) => i.sig.ident.to_string(),
            Item::Static(i) => i.ident.to_string(),
            Item::Struct(i) => i.ident.to_string(),
            Item::Trait(i) => i.ident.to_string(),
            Item::Type(i) => i.ident.to_string(),
            Item::Macro(i) => match words_name(&i.mac) {
                Some(name) => name,
                None => continue,
            },
            _ => continue,
        };
        module.items.insert(name, uses(item));
    }
}

/// The struct a `words!` writes.
fn words_name(mac: &Macro) -> Option<String> {
    mac.path.segments.last().filter(|s| s.ident == "words")?;
    let mut trees = mac.tokens.clone().into_iter().skip_while(|tree| !matches!(tree, TokenTree::Ident(i) if i == "struct"));
    trees.next()?;
    trees.next().map(|name| name.to_string())
}

fn imports(tree: &UseTree, mut before: Path, module: &mut Module) {
    match tree {
        UseTree::Path(p) => {
            before.push(p.ident.to_string());
            imports(&p.tree, before, module);
        }
        UseTree::Name(n) if n.ident == "self" => {
            if let Some(name) = before.last().cloned() {
                module.imports.insert(name, before);
            }
        }
        UseTree::Name(n) => {
            before.push(n.ident.to_string());
            module.imports.insert(n.ident.to_string(), before);
        }
        UseTree::Rename(r) => {
            if r.ident != "self" {
                before.push(r.ident.to_string());
            }
            module.imports.insert(r.rename.to_string(), before);
        }
        UseTree::Glob(_) => module.globs.push(before),
        UseTree::Group(g) => g.items.iter().for_each(|tree| imports(tree, before.clone(), module)),
    }
}

fn uses(item: &Item) -> Uses {
    let mut reader = Reader::default();
    reader.visit_item(item);
    reader.uses
}

#[derive(Default)]
struct Reader {
    uses: Uses,
}

/// The paths in the tokens of a macro.
fn token_paths(tokens: TokenStream, out: &mut Vec<Path>) {
    let mut path: Path = Vec::new();
    let mut colons = 0;
    for tree in tokens {
        match tree {
            TokenTree::Ident(name) => {
                if colons != 2 && !path.is_empty() {
                    out.push(std::mem::take(&mut path));
                }
                path.push(name.to_string());
                colons = 0;
            }
            TokenTree::Punct(p) if p.as_char() == ':' => colons += 1,
            other => {
                if !path.is_empty() {
                    out.push(std::mem::take(&mut path));
                }
                colons = 0;
                if let TokenTree::Group(group) = other {
                    token_paths(group.stream(), out);
                }
            }
        }
    }
    if !path.is_empty() {
        out.push(path);
    }
}

/// The panels a pattern names, when it names nothing else.
fn panels_of(pat: &Pat) -> Option<Vec<String>> {
    match pat {
        Pat::Path(p) => {
            let mut last = p.path.segments.iter().rev();
            let panel = last.next()?.ident.to_string();
            last.next().filter(|s| s.ident == PANELS).map(|_| vec![panel])
        }
        Pat::Or(any) => any.cases.iter().map(panels_of).collect::<Option<Vec<_>>>().map(|all| all.concat()),
        _ => None,
    }
}

impl<'ast> Visit<'ast> for Reader {
    fn visit_path(&mut self, path: &'ast syn::Path) {
        self.uses.paths.push(path.segments.iter().map(|s| s.ident.to_string()).collect());
        visit::visit_path(self, path);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        token_paths(mac.tokens.clone(), &mut self.uses.paths);
    }

    fn visit_arm(&mut self, arm: &'ast Arm) {
        let Some(panels) = panels_of(&arm.pat) else { return visit::visit_arm(self, arm) };
        let mut inner = Reader::default();
        inner.visit_expr(&arm.body);
        for panel in panels {
            self.uses.panels.push((panel, inner.uses.paths.clone()));
        }
        self.uses.panels.append(&mut inner.uses.panels);
    }

    // `PanelDef::replaces` lists the panels of the old window that one of the new opens instead of.
    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if call.method == "replaces" { self.visit_expr(&call.receiver) } else { visit::visit_expr_method_call(self, call) }
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        if !is_test(&item.attrs) {
            visit::visit_item_fn(self, item);
        }
    }
}

/// An item: its module and its name.
type Node = (Path, String);

/// What the walk has reached.
#[derive(Debug)]
pub struct Reach {
    modules: HashMap<Path, Module>,
    reached: HashSet<Node>,
}

/// How many imports in a row are followed.
const MAX_IMPORTS: usize = 8;

impl Reach {
    pub fn new(modules: Vec<Module>) -> Reach {
        let modules: HashMap<Path, Module> = modules.into_iter().map(|m| (m.path.clone(), m)).collect();
        let mut reach = Reach { modules, reached: HashSet::new() };
        reach.walk();
        reach
    }

    /// Whether only the window with panels shows the texts of the item `name` of the module `path`.
    pub fn is_old(&self, path: &Path, name: &str) -> bool {
        if !in_old_window(path) {
            return false;
        }
        let node = self.find(path, &[name.to_owned()], MAX_IMPORTS).unwrap_or_else(|| (path.clone(), name.to_owned()));
        !self.reached.contains(&node)
    }

    fn walk(&mut self) {
        // What each item uses, with the blocks of its type wherever they stand.
        let mut edges: HashMap<Node, Vec<Node>> = HashMap::new();
        let mut panels: HashMap<String, Vec<Node>> = HashMap::new();
        let mut named: HashSet<String> = HashSet::new();
        for module in self.modules.values() {
            let of_items = module.items.iter().map(|(name, uses)| ((module.path.clone(), name.clone()), uses));
            let of_impls = module.impls.iter().map(|(name, uses)| {
                let node = self.find(&module.path, std::slice::from_ref(name), MAX_IMPORTS);
                (node.unwrap_or_else(|| (module.path.clone(), name.clone())), uses)
            });
            for (node, uses) in of_items.chain(of_impls) {
                let found = |paths: &[Path]| paths.iter().filter_map(|path| self.find(&module.path, path, MAX_IMPORTS)).collect::<Vec<Node>>();
                edges.entry(node).or_default().extend(found(&uses.paths));
                for (panel, paths) in &uses.panels {
                    panels.entry(panel.clone()).or_default().extend(found(paths));
                }
                if module.path.first().is_some_and(|first| first == "places") {
                    let all = uses.paths.iter().chain(uses.panels.iter().flat_map(|(_, paths)| paths));
                    named.extend(all.filter_map(|path| {
                        let mut last = path.iter().rev();
                        let panel = last.next()?;
                        last.next().filter(|name| *name == PANELS).map(|_| panel.clone())
                    }));
                }
            }
        }
        let is_cut = |(path, name): &Node| path.len() == 1 && path.first().is_some_and(|p| p == OLD_WINDOW.0) && name == OLD_WINDOW.1;
        let mut open: Vec<Node> = edges.keys().filter(|(path, _)| !in_old_window(path)).cloned().collect();
        open.extend(named.iter().filter_map(|panel| panels.get(panel)).flatten().cloned());
        while let Some(node) = open.pop() {
            if is_cut(&node) || !self.reached.insert(node.clone()) {
                continue;
            }
            open.extend(edges.get(&node).into_iter().flatten().filter(|next| !self.reached.contains(*next)).cloned());
        }
    }

    /// The item that `path` names in the module `from`, or `None` for one of another crate.
    fn find(&self, from: &Path, path: &[String], imports: usize) -> Option<Node> {
        let imports = imports.checked_sub(1)?;
        let (first, rest) = path.split_first()?;
        let join = |module: &[String], rest: &[String]| [module, rest].concat();
        match first.as_str() {
            "crate" => return self.absolute(rest, imports),
            "self" => return self.absolute(&join(from, rest), imports),
            "super" => {
                let ups = path.iter().take_while(|part| *part == "super").count();
                let above = from.get(..from.len().checked_sub(ups)?)?;
                return self.absolute(&join(above, path.get(ups..)?), imports);
            }
            _ => {}
        }
        let module = self.modules.get(from)?;
        if module.items.contains_key(first) {
            return Some((from.clone(), first.clone()));
        }
        if let Some(import) = module.imports.get(first) {
            // `use panels::x` in a module that has a submodule `panels`, too, starts here.
            let whole = join(import, rest);
            return if import.first() == Some(first) { self.absolute(&join(from, &whole), imports) } else { self.find(from, &whole, imports) };
        }
        if self.modules.contains_key(&join(from, std::slice::from_ref(first))) {
            return self.absolute(&join(from, path), imports);
        }
        module.globs.iter().find_map(|glob| self.find(from, &join(glob, path), imports))
    }

    /// The item at `path` from the root of the crate.
    fn absolute(&self, path: &[String], imports: usize) -> Option<Node> {
        let (module, rest) = (0..=path.len()).rev().find_map(|at| {
            let (module, rest) = path.split_at_checked(at)?;
            self.modules.contains_key(module).then_some((module, rest))
        })?;
        let name = rest.first()?;
        let known = self.modules.get(module)?;
        if known.items.contains_key(name) || known.impls.iter().any(|(of, _)| of == name) && !known.imports.contains_key(name) {
            return Some((module.to_vec(), name.clone()));
        }
        self.find(&module.to_vec(), rest, imports)
    }
}

fn in_old_window(path: &[String]) -> bool {
    path.first().is_some_and(|first| first == "shell" || first == "panels")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(file: &str, code: &str) -> Module {
        read(module_path(file), &syn::parse_file(code).expect("code"))
    }

    /// A view of the old window counts as reached through a name, an import, a type's block or a panel the new window
    /// opens, and not through the function that draws the old window.
    #[test]
    fn what_the_new_window_shows_is_reached() {
        let reach = Reach::new(vec![
            module("lib.rs", "pub mod app; pub mod places; pub mod shell; pub mod panels;"),
            module("app/mod.rs", "use crate::shell; pub struct App { rail: shell::rail::Rail } impl App { fn ui(&self) { shell::show(self) } }"),
            module(
                "places/mod.rs",
                "use crate::shell::dock::{self, PanelId}; use crate::panels::widgets::*; const OPENS: &[PanelDef] = &[old(PanelId::Layers), new().replaces(&[PanelId::Audit])]; fn show() { dock::show_panel(); slider(); let _ = format!(\"{}\", crate::panels::attributes::NAMES); }",
            ),
            module(
                "shell/mod.rs",
                "pub mod dock; pub mod rail; mod bars; pub use bars::status; pub fn show(a: &App) { bars::options(); rail::draw(); }",
            ),
            module("shell/bars.rs", "pub fn options() {} pub fn status() {}"),
            module("shell/rail.rs", "pub struct Rail; pub fn draw() {} fn held() {} impl Rail { fn f() { held() } }"),
            module(
                "shell/dock.rs",
                "use crate::panels; pub enum PanelId { Layers, Audit } pub fn show_panel(p: PanelId) { match p { PanelId::Layers => panels::layers::show(), PanelId::Audit => panels::audit::show() } }",
            ),
            module("panels/mod.rs", "pub mod layers; pub mod audit; pub mod widgets; pub mod attributes;"),
            module(
                "panels/layers.rs",
                "craft::ui::words! { pub struct LayerWords { a: \"x.a\" = \"A\"; } } pub fn show() { env.words::<LayerWords>(); }",
            ),
            module(
                "panels/audit.rs",
                "craft::ui::words! { pub struct AuditWords { a: \"x.a\" = \"A\"; } } pub fn show() { env.words::<AuditWords>(); }",
            ),
            module("panels/widgets.rs", "pub fn slider() {} pub fn dial() {}"),
            module("panels/attributes.rs", "pub const NAMES: &str = \"\";"),
        ]);
        let old = |file: &str, name: &str| reach.is_old(&module_path(file), name);
        for (file, name) in [
            ("shell/dock.rs", "show_panel"),
            ("shell/rail.rs", "held"),
            ("panels/layers.rs", "LayerWords"),
            ("panels/widgets.rs", "slider"),
            ("panels/attributes.rs", "NAMES"),
            ("places/mod.rs", "show"),
        ] {
            assert!(!old(file, name), "{file} {name}");
        }
        for (file, name) in [
            ("shell/mod.rs", "show"),
            ("shell/bars.rs", "options"),
            ("shell/rail.rs", "draw"),
            ("panels/audit.rs", "AuditWords"),
            ("panels/widgets.rs", "dial"),
        ] {
            assert!(old(file, name), "{file} {name}");
        }
    }
}
