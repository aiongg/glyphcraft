//! Rules read back from the condition a guide or a metric line keeps, which is text.

use glyphcraft_glyphquery::{
    Attr, Expr, GroupKind, Literal, MAX_GROUP_DEPTH, MAX_RULES, Op, Property, Rule, RuleNode, RuleOp, RuleTree, RuleValue, Test, parse_predicate,
};

/// The rules `condition` stands for. What no rule of a scope says is a typed condition, and so is all of it when it has too
/// many parts or can't be read.
pub fn tree(condition: &str) -> RuleTree {
    let typed = || RuleTree { kind: GroupKind::All, rules: vec![RuleNode::Rule(typed(condition.to_owned()))] };
    let Ok(expr) = parse_predicate(condition) else { return typed() };
    let mut count = 0;
    let tree = match node(&expr, 1, &mut count) {
        RuleNode::Group(group) => group,
        rule => RuleTree { kind: GroupKind::All, rules: vec![rule] },
    };
    if count > MAX_RULES { typed() } else { tree }
}

fn typed(text: String) -> Rule {
    Rule { property: Property::Custom, op: RuleOp::Is, value: RuleValue::Text(text) }
}

fn node(expr: &Expr, depth: usize, count: &mut usize) -> RuleNode {
    *count = count.saturating_add(1);
    if let Some(rule) = rule(expr) {
        return RuleNode::Rule(rule);
    }
    let group = match expr {
        Expr::All(parts) => Some((GroupKind::All, parts)),
        Expr::Any(parts) => Some((GroupKind::Any, parts)),
        Expr::Not(inner) => match &**inner {
            Expr::Any(parts) => Some((GroupKind::None, parts)),
            _ => None,
        },
        Expr::Test(_) => None,
    };
    match group.filter(|(_, parts)| !parts.is_empty() && depth < MAX_GROUP_DEPTH && *count <= MAX_RULES) {
        Some((kind, parts)) => {
            RuleNode::Group(RuleTree { kind, rules: parts.iter().map(|part| node(part, depth.saturating_add(1), &mut *count)).collect() })
        }
        None => RuleNode::Rule(typed(expr.to_string())),
    }
}

/// The rule that is compiled to just this.
fn rule(expr: &Expr) -> Option<Rule> {
    let rule = match expr {
        Expr::Not(inner) => {
            let rule = rule(inner)?;
            let op = match rule.op {
                RuleOp::Is => RuleOp::IsNot,
                RuleOp::Contains => RuleOp::DoesNotContain,
                _ => return None,
            };
            Rule { op, ..rule }
        }
        Expr::All(parts) => {
            let [Expr::Test(category), child] = &**parts else { return None };
            // A child is a subcategory, or a case that older files keep as one.
            let child = match child {
                Expr::Any(either) => either.first()?,
                one => one,
            };
            let Expr::Test(child) = child else { return None };
            let (Literal::Str(category), Literal::Str(child)) = (&category.value, &child.value) else { return None };
            Rule { property: Property::Category, op: RuleOp::Is, value: RuleValue::Text(format!("{category}/{child}")) }
        }
        Expr::Test(test) => {
            let property = match test.attr {
                Attr::Category => Property::Category,
                Attr::Script => Property::Script,
                Attr::Case => Property::Case,
                Attr::Name => Property::GlyphName,
                _ => return None,
            };
            let op = match test.op {
                Op::Eq => RuleOp::Is,
                Op::Ne => RuleOp::IsNot,
                Op::Contains => RuleOp::Contains,
                Op::BeginsWith => RuleOp::BeginsWith,
                Op::EndsWith => RuleOp::EndsWith,
                Op::Matches => RuleOp::Matches,
                _ => return None,
            };
            let value = match &test.value {
                Literal::Str(text) => text.clone(),
                Literal::Pattern(pattern) => pattern.source().to_owned(),
                _ => return None,
            };
            let rule = Rule { property, op, value: RuleValue::Text(value) };
            if op == RuleOp::IsNot {
                // A rule about a category or a case is compiled to NOT with the comparison.
                let is = Expr::Test(Test { op: Op::Eq, ..test.clone() });
                return means(&Rule { op: RuleOp::Is, ..rule.clone() }, &is).then_some(rule);
            }
            rule
        }
        Expr::Any(_) => return None,
    };
    means(&rule, expr).then_some(rule)
}

fn means(rule: &Rule, expr: &Expr) -> bool {
    rule.property.ops().contains(&rule.op) && rule.compile().is_ok_and(|own| own.to_string() == expr.to_string())
}
