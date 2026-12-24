//! The words of the rules in Features, and how the engine's reasons are said.

use super::book::Stuck;
use super::draft::{Lack, What};
use super::fill;

craft::ui::words! {
    /// The words of the rules.
    pub struct RuleWords {
        /// The list of rules, as assistive technology names it.
        rules: "glyphcraftRules.rules" = "Rules";
        make: "glyphcraftRules.make" = "Make a rule";
        empty: "glyphcraftRules.empty" = "No rules yet. Make the first one: choose what it does and type the letters.";
        empty_shared: "glyphcraftRules.emptyShared" = "No rules here";
        code: "glyphcraftRules.code" = "Code";
        code_tip: "glyphcraftRules.codeTip" = "Show the rules as code beside the pictures";
        /// Beside the head: `{count}` is a number.
        count: "glyphcraftRules.count" = "{count} rules";
        cut: "glyphcraftRules.cut" = "The font has more rules than are shown";
        apps_name: "glyphcraftRules.appsName" = "The name apps show";

        // What a rule does.
        what: "glyphcraftRules.what" = "What the rule does";
        form: "glyphcraftRules.form" = "Another form";
        join: "glyphcraftRules.join" = "Several letters become one";
        split: "glyphcraftRules.split" = "One becomes several";
        choice: "glyphcraftRules.choice" = "A choice of forms";
        beside: "glyphcraftRules.beside" = "Only beside certain letters";
        not: "glyphcraftRules.not" = "Not here";

        // The places of a rule.
        before: "glyphcraftRules.before" = "After any of these";
        before_more: "glyphcraftRules.beforeMore" = "And before that";
        letters: "glyphcraftRules.letters" = "Letters";
        any_letters: "glyphcraftRules.anyLetters" = "Any of these letters";
        stay: "glyphcraftRules.stay" = "These stay as they are";
        after: "glyphcraftRules.after" = "Before any of these";
        after_more: "glyphcraftRules.afterMore" = "And after that";
        becomes: "glyphcraftRules.becomes" = "Become";
        one_of: "glyphcraftRules.oneOf" = "One of these";
        more_beside: "glyphcraftRules.moreBeside" = "One more letter further on";
        clear: "glyphcraftRules.clear" = "Clear";
        type_tip: "glyphcraftRules.typeTip" = "Type letters, or press them below. f_i or /name is a letter by its name, @name a list of letters";

        // Ways to finish it.
        endings: "glyphcraftRules.endings" = "Every letter with a form ending in…";
        offers: "glyphcraftRules.offers" = "In this font";
        /// Before the other way to read what one typed: a letter by its name, or a row of letters.
        either: "glyphcraftRules.either" = "Or";
        joined_forms: "glyphcraftRules.joinedForms" = "Their forms in a word too";
        everywhere: "glyphcraftRules.everywhere" = "For every language";
        language: "glyphcraftRules.language" = "For which language";
        /// Every language of a script; `{script}` is its name.
        all_of: "glyphcraftRules.allOf" = "{script}, every language";
        only_for: "glyphcraftRules.onlyFor" = "only {language}";
        in_language: "glyphcraftRules.inLanguage" = "{line}, in {language}";
        keep: "glyphcraftRules.keep" = "Keep the rule";
        keep_take: "glyphcraftRules.keepTake" = "Take over and keep";
        cancel: "glyphcraftRules.cancel" = "Cancel";
        trying: "glyphcraftRules.trying" = "Trying it…";
        works: "glyphcraftRules.works" = "It works: see the line above";

        // A chosen rule.
        change: "glyphcraftRules.change" = "Change…";
        take_out: "glyphcraftRules.takeOut" = "Take out";
        earlier: "glyphcraftRules.earlier" = "Run earlier";
        later: "glyphcraftRules.later" = "Run later";
        order_tip: "glyphcraftRules.orderTip" = "Of two rules for the same letter the earlier one acts";
        take_over: "glyphcraftRules.takeOver" = "Take over";
        open_shared: "glyphcraftRules.openShared" = "Go to its code";
        stays: "glyphcraftRules.stays" = "stays";
        goes: "glyphcraftRules.goes" = "goes away";
        /// `{name}` is the name of shared rules.
        runs: "glyphcraftRules.runs" = "Runs the shared rules “{name}”";
        named: "glyphcraftRules.named" = "by shared rules";
        in_lookup: "glyphcraftRules.inLookup" = "in “{name}”";
        with_condition: "glyphcraftRules.withCondition" = "in some weights";
        with_flags: "glyphcraftRules.withFlags" = "looks past some letters";

        // Why a rule can't be changed here.
        generated: "glyphcraftRules.generated" = "This feature is written for you. Take it over to change it: it is then yours, and no longer brought up to date by itself.";
        stuck_moves: "glyphcraftRules.stuckMoves" = "This rule moves letters or their space: change it in the code.";
        stuck_named: "glyphcraftRules.stuckNamed" = "Rules with a name of their own do the change here: change those, or the code.";
        stuck_runs: "glyphcraftRules.stuckRuns" = "This line runs other rules: change those.";
        stuck_several: "glyphcraftRules.stuckSeveral" = "This rule lists several exceptions: change it in the code.";
        stuck_code: "glyphcraftRules.stuckCode" = "This part can only be shown as code: change it there.";
        stuck_set: "glyphcraftRules.stuckSet" = "A list in this rule can't be read whole: change it in the code.";

        // What is missing.
        lack_letters: "glyphcraftRules.lackLetters" = "Type the letters the rule is for";
        lack_two: "glyphcraftRules.lackTwo" = "Type the letters that join, two or more";
        lack_result: "glyphcraftRules.lackResult" = "Choose what they become";
        lack_parts: "glyphcraftRules.lackParts" = "Type the letters it becomes, two or more";
        lack_one: "glyphcraftRules.lackOne" = "Several letters become one: name just one letter here";
        lack_beside: "glyphcraftRules.lackBeside" = "Type a letter that stands before or after";
        /// `{from}` letters and `{to}` forms.
        lack_count: "glyphcraftRules.lackCount" = "{from} letters and {to} forms: give each letter its form, in the same order";
        /// `{letter}` is not in the font.
        lack_unknown: "glyphcraftRules.lackUnknown" = "This font has no {letter}";
        lack_same: "glyphcraftRules.lackSame" = "Nothing is changed yet";

        // What the engine refuses.
        gone: "glyphcraftRules.gone" = "The rule was changed or taken out meanwhile. Choose it again.";
        no_move: "glyphcraftRules.noMove" = "These two rules hold for different languages or stand in different parts of the code, so they can't change places.";
        comment: "glyphcraftRules.comment" = "There is a note inside this rule, which would be lost: change it in the code.";
        /// `{why}` is what the compiler says.
        no_compile: "glyphcraftRules.noCompile" = "The rule does not work with the rest of the font: {why}. Change its letters, or look at the code.";
        no_change: "glyphcraftRules.noChange" = "Not possible: {why}";
        /// Before a warning of the engine.
        warning: "glyphcraftRules.warning" = "Look at this: {why}";

        key_rule: "glyphcraftRules.keyRule" = "rule";
        key_make: "glyphcraftRules.keyMake" = "make a rule";
        key_change: "glyphcraftRules.keyChange" = "change";
        key_out: "glyphcraftRules.keyOut" = "take out";
        key_order: "glyphcraftRules.keyOrder" = "earlier, later";
        key_code: "glyphcraftRules.keyCode" = "code";
        key_keep: "glyphcraftRules.keyKeep" = "keep the rule";
        key_back: "glyphcraftRules.keyBack" = "back";
    }
}

/// The kinds of rules one chooses from, with whether they look at the letters beside.
pub const KINDS: [(What, bool); 6] =
    [(What::Form, false), (What::Join, false), (What::Split, false), (What::Choice, false), (What::Form, true), (What::Not, true)];

impl RuleWords {
    pub fn kind(&self, (what, beside): (What, bool)) -> &str {
        match (what, beside) {
            (What::Form, false) => self.form.as_str(),
            (What::Form, true) => self.beside.as_str(),
            (What::Join, _) => self.join.as_str(),
            (What::Split, _) => self.split.as_str(),
            (What::Choice, _) => self.choice.as_str(),
            (What::Not, _) => self.not.as_str(),
        }
    }

    pub fn stuck(&self, why: Stuck) -> &str {
        match why {
            Stuck::Moves => self.stuck_moves.as_str(),
            Stuck::Named => self.stuck_named.as_str(),
            Stuck::Runs => self.stuck_runs.as_str(),
            Stuck::Several => self.stuck_several.as_str(),
            Stuck::Code => self.stuck_code.as_str(),
        }
    }

    pub fn lack(&self, lack: &Lack) -> String {
        match lack {
            Lack::Letters => self.lack_letters.as_str().to_string(),
            Lack::Two => self.lack_two.as_str().to_string(),
            Lack::Result => self.lack_result.as_str().to_string(),
            Lack::One => self.lack_one.as_str().to_string(),
            Lack::Parts => self.lack_parts.as_str().to_string(),
            Lack::Beside => self.lack_beside.as_str().to_string(),
            Lack::Count(from, to) => fill(&fill(self.lack_count.as_str(), "from", &from.to_string()), "to", &to.to_string()),
            Lack::Unknown(letter) => fill(self.lack_unknown.as_str(), "letter", letter),
            Lack::Same => self.lack_same.as_str().to_string(),
        }
    }

    /// A refusal of the engine in the words of the window, with what one can do.
    pub fn refusal(&self, message: &str) -> String {
        // The message begins with the command that refuses.
        let said = message.split_once(": ").filter(|(command, _)| command.starts_with("font.features.")).map_or(message, |(_, said)| said);
        if said.contains("there is no rule `") || said.contains("no longer where it was read") {
            return self.gone.as_str().to_string();
        }
        if said.contains("is written by the app") {
            return self.generated.as_str().to_string();
        }
        if said.contains("hold for different") || said.contains("stand in different entries") {
            return self.no_move.as_str().to_string();
        }
        if said.contains("has a comment inside") {
            return self.comment.as_str().to_string();
        }
        let short = said.trim_end_matches(". Nothing was changed").trim_end_matches('.');
        match said.split_once("not compile: ") {
            Some((_, why)) => fill(self.no_compile.as_str(), "why", why.trim_end_matches(". Nothing was changed").trim_end_matches('.')),
            None => fill(self.no_change.as_str(), "why", short),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::RuleWords;

    #[test]
    fn a_refusal_says_why_without_the_command() {
        let words = RuleWords::default();
        let said = words.refusal("font.features.addRule: the rule `sub a by b;` does not compile: glyph `b` is not in the font. Nothing was changed");
        assert!(said.contains("glyph `b` is not in the font. Change"), "{said}");
        assert!(!said.contains("addRule") && !said.contains("Nothing was changed"), "{said}");
        assert_eq!(words.refusal("font.features.setRule: there is no rule `x`: it was changed"), words.gone.as_str());
    }
}
