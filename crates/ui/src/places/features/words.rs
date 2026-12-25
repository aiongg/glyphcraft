//! The words of the rules in Features, and how the engine's reasons are said.

use super::book::{Does, Rule};
use super::draft::{Lack, What};
use super::fill;
use crate::app::plain_text;
use crate::app::tongue::Tongue;

craft::ui::words! {
    /// The words of the rules.
    pub struct RuleWords {
        make: "glyphcraftRules.make" = "Add Rule";
        empty_shared: "glyphcraftRules.emptyShared" = "No rules";
        cut: "glyphcraftRules.cut" = "More rules in the code";

        // What a rule does.
        what: "glyphcraftRules.what" = "Kind of rule";
        form: "glyphcraftRules.form" = "Replace Glyph";
        join: "glyphcraftRules.join" = "Join Glyphs";
        split: "glyphcraftRules.split" = "Split Glyph";
        choice: "glyphcraftRules.choice" = "Choice of Glyphs";
        beside: "glyphcraftRules.beside" = "Replace in Context";
        not: "glyphcraftRules.not" = "Keep in Context";
        gone: "glyphcraftRules.goneKind" = "Remove Glyph";
        pair: "glyphcraftRules.pair" = "Kerning pair";
        mark: "glyphcraftRules.mark" = "Place Mark";
        moves: "glyphcraftRules.moves" = "Move Glyph";
        run: "glyphcraftRules.run" = "Run Lookup";
        written: "glyphcraftRules.written" = "Code";

        // The places of a rule.
        before: "glyphcraftRules.before" = "Before";
        before_more: "glyphcraftRules.beforeMore" = "Further before";
        letters: "glyphcraftRules.letters" = "Glyphs";
        stay: "glyphcraftRules.stay" = "Unchanged";
        after: "glyphcraftRules.after" = "After";
        after_more: "glyphcraftRules.afterMore" = "Further after";
        becomes: "glyphcraftRules.becomes" = "Result";
        one_of: "glyphcraftRules.oneOf" = "Choices";
        more_beside: "glyphcraftRules.moreBeside" = "Add Glyph";
        clear: "glyphcraftRules.clear" = "Clear";
        type_tip: "glyphcraftRules.typeTip" = "Characters, /name, @list";

        // Ways to finish it.
        endings: "glyphcraftRules.endings" = "All glyphs with ending";
        offers: "glyphcraftRules.offers" = "Suggested";
        /// Before the other way to read what one typed: a letter by its name, or a row of letters.
        either: "glyphcraftRules.either" = "Or";
        /// The other way to read what was typed.
        or_read: "glyphcraftRules.orRead" = "Or {reading}";
        /// The glyphs under a field of a rule, by the name of the field.
        letters_of: "glyphcraftRules.lettersOf" = "{place}, Glyphs";
        joined_forms: "glyphcraftRules.joinedForms" = "Add Positional Forms";
        everywhere: "glyphcraftRules.everywhere" = "All languages";
        language: "glyphcraftRules.language" = "Language";
        /// Every language of a script; `{script}` is its name.
        all_of: "glyphcraftRules.allOf" = "{script}";
        /// A language that stands in the list for another script too.
        in_script: "glyphcraftRules.inScript" = "{language} ({script})";
        keep: "glyphcraftRules.keep" = "Add Rule";
        keep_change: "glyphcraftRules.keepChange" = "Change Rule";
        cancel: "glyphcraftRules.cancel" = "Cancel";
        trying: "glyphcraftRules.trying" = "Checking…";

        // A chosen rule.
        menu: "glyphcraftRules.menu" = "Rule Menu";
        change: "glyphcraftRules.change" = "Edit Rule";
        take_out: "glyphcraftRules.takeOut" = "Delete Rule";
        earlier: "glyphcraftRules.earlier" = "Move Up";
        later: "glyphcraftRules.later" = "Move Down";
        show_code: "glyphcraftRules.showCode" = "Show in Code";
        take_over: "glyphcraftRules.takeOver" = "Turn Off Automatic Update";
        open_shared: "glyphcraftRules.openShared" = "Show Shared Code";
        go_kerning: "glyphcraftRules.goKerning" = "Edit Kerning";
        go_marks: "glyphcraftRules.goMarks" = "Edit Marks";
        stays: "glyphcraftRules.stays" = "unchanged";
        goes: "glyphcraftRules.goes" = "removed";
        /// `{name}` is the name of shared rules.
        runs: "glyphcraftRules.runs" = "{name}";
        named: "glyphcraftRules.named" = "by lookup";
        in_lookup: "glyphcraftRules.inLookup" = "Lookup {name}";
        with_condition: "glyphcraftRules.withCondition" = "Only on part of an axis";
        with_flags: "glyphcraftRules.withFlags" = "Skips glyphs";

        /// The rules that change the letters of this exception stand where it does not reach them.
        idle_mend: "glyphcraftRules.idleMend" = "No effect: other rules still replace these glyphs";
        mend: "glyphcraftRules.mend" = "Apply to These Rules";
        /// No rule that the exception could keep letters from changes them.
        idle: "glyphcraftRules.idle" = "No effect: no rule here changes these glyphs";
        /// The same beside the row.
        no_effect: "glyphcraftRules.noEffect" = "No effect";

        /// Why a rule can't be changed here.
        stuck: "glyphcraftRules.stuck" = "Editable only in the code";
        stuck_file: "glyphcraftRules.stuckFile" = "Editable only in its file";
        stuck_set: "glyphcraftRules.stuckSet" = "Glyph list not readable";
        /// Keeping the rule does this to a feature the app writes.
        generated: "glyphcraftRules.generated" = "Turns off automatic update";

        // What is missing.
        lack_letters: "glyphcraftRules.lackLetters" = "Glyphs missing";
        lack_two: "glyphcraftRules.lackTwo" = "Two or more glyphs needed";
        lack_result: "glyphcraftRules.lackResult" = "Result missing";
        lack_parts: "glyphcraftRules.lackParts" = "Two or more glyphs needed in the result";
        lack_one: "glyphcraftRules.lackOne" = "Only one glyph in the result";
        lack_beside: "glyphcraftRules.lackBeside" = "Glyph before or after missing";
        /// `{from}` letters and `{to}` forms.
        lack_count: "glyphcraftRules.lackCount" = "Glyphs: {from}, results: {to}";
        /// `{letter}` is not in the font.
        lack_unknown: "glyphcraftRules.lackUnknown" = "Not in the font: {letter}";

        // What the engine refuses.
        was_changed: "glyphcraftRules.gone" = "Rule changed or deleted meanwhile";
        no_move: "glyphcraftRules.noMove" = "Different languages or lookups";
        comment: "glyphcraftRules.comment" = "Comment inside the rule";
        /// `{why}` is what the compiler says.
        no_compile: "glyphcraftRules.noCompile" = "Error in the code: {why}";
        no_change: "glyphcraftRules.noChange" = "Not possible: {why}";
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

    /// What `rule` of the feature `tag` does.
    pub fn does(&self, rule: &Rule, tag: &str) -> &str {
        let beside = !rule.before.is_empty() || !rule.after.is_empty();
        match rule.does {
            Does::Form | Does::Join | Does::Split | Does::Choice if beside => self.beside.as_str(),
            Does::Form => self.form.as_str(),
            Does::Join => self.join.as_str(),
            Does::Split => self.split.as_str(),
            Does::Choice => self.choice.as_str(),
            Does::Gone => self.gone.as_str(),
            Does::Not => self.not.as_str(),
            Does::Moves if tag == "kern" => self.pair.as_str(),
            Does::Moves if matches!(tag, "mark" | "mkmk" | "abvm" | "blwm") => self.mark.as_str(),
            Does::Moves => self.moves.as_str(),
            Does::Named | Does::Runs => self.run.as_str(),
            Does::Code => self.written.as_str(),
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
            Lack::Same => String::new(),
            Lack::Gone => self.was_changed.as_str().to_string(),
        }
    }

    /// A refusal of the engine in the words of the window.
    pub fn refusal(&self, message: &str, t: &Tongue) -> String {
        // The message begins with the command that refuses.
        let said = message.split_once(": ").filter(|(command, _)| command.starts_with("font.features.")).map_or(message, |(_, said)| said);
        if said.contains("there is no rule `") || said.contains("no longer where it was read") {
            return self.was_changed.as_str().to_string();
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
            Some((_, why)) => fill(
                self.no_compile.as_str(),
                "why",
                &plain_text::reason(t, why.trim_end_matches(". Nothing was changed").trim_end_matches('.'), None),
            ),
            None => fill(self.no_change.as_str(), "why", &plain_text::reason(t, short, None)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::RuleWords;
    use crate::app::tongue::Tongue;

    #[test]
    fn a_refusal_says_why_without_the_command() {
        let (words, t) = (RuleWords::default(), Tongue::default());
        let why = "font.features.addRule: the rule `sub a by b;` does not compile: glyph `b` is not in the font. Nothing was changed";
        let said = words.refusal(why, &t);
        assert!(said.ends_with("glyph “b” is not in the font"), "{said}");
        assert!(!said.contains("addRule") && !said.contains("Nothing was changed"), "{said}");
        assert_eq!(words.refusal("font.features.setRule: there is no rule `x`: it was changed", &t), words.was_changed.as_str());
    }
}
