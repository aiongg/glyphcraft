//! The texts of the pages. All of them are our own.

use super::Page;
use crate::places::PlaceCx;
use crate::places::shared::doc::Doc;
use crate::places::shared::order::Kind;
use crate::places::shared::scripts::script_of;
use crate::places::shared::words::{Drawn, Words};

/// Most characters a page takes.
pub const MAX_TEXT: usize = 20_000;
/// Most letters shown in words, and the words beside each.
const MAX_LETTERS: usize = 120;
const WORDS_EACH: usize = 5;
/// Most characters of a page made of the font's own characters.
const OWN: usize = 400;
/// How many words the paragraphs of a page made of them have: the headline, the first lines, the text, the small text.
const PARTS: [usize; 5] = [2, 10, 60, 50, 40];
/// With fewer words than this a page has rows of their letters too, and one of fewer characters than this has rows of them.
const FEW_WORDS: usize = 12;
const FEW: usize = 40;
/// How many rows those are, and how long they are in turn.
const ROWS: usize = 24;
const LONG: [usize; 6] = [4, 6, 3, 7, 5, 2];
/// Most orders the words of a page come in before the first one again.
const ORDERS: usize = 16;
/// The characters a line made of words has at least, and about the most.
const LINE: (usize, usize) = (16, 32);
/// How many of the letters of a page's own text have to be drawn: so many of so many.
const MOST: (usize, usize) = (5, 6);

const STORY: &str = "Weather\nfrom Väderö\n\n\
    Yvonne Tall kept the tower for forty years and wrote down the wind every third hour.\n\n\
    “Two ships waited off Ytterby,” she wrote on 11 March; “a third ran for Avonmouth.” By seven the wave tops were \
    white, and you could hear the far buoy over the rocks. Tove lit the lamp early. Fog came in from the west, very low, \
    and took the yard, the well and the flagpole, in that order.\n\n\
    A quiet week has its own page: Tuesday, no wind. Wednesday, no wind. Thursday, a jay on the roof, fourteen geese, and \
    Yörük the cat asleep in the rain gauge.\n\n\
    Wind 17 knots, 1021 hPa, 4 °C, sea 2.5 m. Read at 7:40 by Y. Tall and T. Wahl; checked in Tönning.";

const GREEK: &str = "Ο καιρός\nστο νησί\n\n\
    Η Αθηνά κράτησε τον φάρο σαράντα χρόνια και έγραφε τον άνεμο κάθε τρεις ώρες.\n\n\
    «Δύο πλοία περίμεναν έξω από το λιμάνι», έγραψε στις 11 Μαρτίου. Ως τις επτά τα κύματα είχαν ασπρίσει και άκουγες τη \
    σημαδούρα πάνω από τα βράχια. Η ομίχλη ήρθε από τη δύση, πολύ χαμηλά, και πήρε την αυλή, το πηγάδι και τον ιστό.\n\n\
    Η ήσυχη εβδομάδα έχει δική της σελίδα: Τρίτη, άπνοια. Τετάρτη, άπνοια. Πέμπτη, μια κίσσα στη στέγη και η γάτα \
    κοιμισμένη στο βροχόμετρο.\n\n\
    Άνεμος 17 κόμβοι, 1021 hPa, 4 °C, θάλασσα 2,5 μ. Ώρα 7:40.";

const CYRILLIC: &str = "Погода\nна острове\n\n\
    Юлия Ветрова сорок лет хранила маяк и каждые три часа записывала ветер.\n\n\
    «Два корабля ждали у входа в бухту», — записала она 11 марта. К семи часам гребни волн побелели, и над скалами был \
    слышен дальний буй. Туман пришёл с запада, совсем низко, и забрал двор, колодец и флагшток, именно в этом порядке.\n\n\
    У тихой недели своя страница: вторник, ветра нет. Среда, ветра нет. Четверг, сойка на крыше, четырнадцать гусей и \
    кошка, уснувшая в дождемере.\n\n\
    Ветер 17 узлов, 1021 гПа, 4 °C, море 2,5 м. Записано в 7:40.";

const HEBREW: &str = "מזג האוויר\nבאי הקטן\n\n\
    יעל שמרה על המגדלור ארבעים שנה ורשמה את הרוח כל שלוש שעות.\n\n\
    ״שתי ספינות חיכו מחוץ לנמל״, כתבה ב־11 במרץ. עד שבע כבר הלבינו ראשי הגלים, ואפשר היה לשמוע את המצוף הרחוק מעל \
    הסלעים. הערפל בא ממערב, נמוך מאוד, ולקח את החצר, את הבאר ואת התורן, בסדר הזה.\n\n\
    לשבוע שקט יש דף משלו: יום שלישי, אין רוח. יום רביעי, אין רוח. יום חמישי, עורבני על הגג וחתול ישן בתוך מד הגשם.\n\n\
    רוח 17 קשר, 4 מעלות, ים 2.5 מטר. נקרא בשעה 7:40.";

const ARABIC: &str = "الطقس\nفي الجزيرة\n\n\
    حرست ليلى المنارة أربعين سنة وكتبت الريح كل ثلاث ساعات.\n\n\
    كتبت في ١١ مارس: «انتظرت سفينتان خارج الميناء». وعند السابعة ابيضّت رؤوس الموج، وكان صوت العوّامة البعيدة يُسمع فوق \
    الصخور. جاء الضباب من الغرب منخفضًا جدًا، وأخذ الساحة والبئر وسارية العلم، بهذا الترتيب.\n\n\
    للأسبوع الهادئ صفحته: الثلاثاء، لا ريح. الأربعاء، لا ريح. الخميس، طائر على السطح وقطة نائمة قرب مقياس المطر.\n\n\
    الريح ١٧ عقدة، الحرارة ٤ درجات، الموج مترين ونصف. قُرئت في ٧:٤٠.";

const GERMAN: &str = "Wetter\nauf der Insel\n\n\
    Yvonne Tall hütete den Leuchtturm vierzig Jahre lang und schrieb alle drei Stunden den Wind auf.\n\n\
    „Zwei Schiffe warteten vor der Bucht“, notierte sie am 11. März. Um sieben waren die Wellenkämme weiß, und über den \
    Felsen hörte man die ferne Boje. Der Nebel kam von Westen, sehr tief, und nahm den Hof, den Brunnen und den Fahnenmast, \
    genau in dieser Reihenfolge.\n\n\
    Eine ruhige Woche hat ihre eigene Seite: Dienstag, kein Wind. Mittwoch, kein Wind. Donnerstag, ein Häher auf dem Dach, \
    vierzehn Gänse, und die Katze schläft neben dem Regenmesser.\n\n\
    Wind 17 Knoten, 1021 hPa, 4 °C, See 2,5 m. Gelesen um 7:40 Uhr.";

const VIETNAMESE: &str = "Thời tiết\ntrên đảo\n\n\
    Bà Yến giữ ngọn hải đăng suốt bốn mươi năm và cứ ba giờ lại ghi hướng gió một lần.\n\n\
    “Hai con tàu đợi ngoài cửa vịnh,” bà viết ngày 11 tháng 3. Đến bảy giờ, đầu sóng đã bạc trắng và nghe rõ tiếng phao xa \
    vọng qua những mỏm đá. Sương mù đến từ phía tây, rất thấp, rồi phủ kín sân, giếng và cột cờ, đúng theo thứ tự ấy.\n\n\
    Một tuần yên tĩnh có trang riêng: thứ Ba, lặng gió. Thứ Tư, lặng gió. Thứ Năm, một con chim đậu trên mái và con mèo ngủ \
    cạnh thùng đo mưa.\n\n\
    Gió 17 hải lý một giờ, 1021 hPa, 4 °C, sóng 2,5 m. Ghi lúc 7:40.";

pub const CAPITALS: &str = "AVONMOUTH\nTYNE 1747\n\n\
    NORTH WAY, TOWER ROAD, 11 VALLEY YARD, PORT OF TALLY\n\n\
    WATER LEVEL 14.70 AT LOW TIDE. LAY THE FAR BUOY TO PORT; KEEP THE TWO WHITE TOWERS IN LINE. AFTER 7:40 WAIT FOR THE \
    PILOT.\n\n\
    No. 1747, 11 × 14 in, $7.50. Call 071 174 7411. £1,100 or €1,240 for 17 days; 41½ m, 70% paid.\n\n\
    AVAILABLE FROM P. T. WAHL, L. YTTER & Y. AVERY, TÖNNING.";

const HINDI: &str = "मौसम\nद्वीप पर\n\n\
    मीरा ने चालीस साल तक प्रकाशस्तंभ की देखभाल की और हर तीन घंटे में हवा का हाल लिखा।\n\n\
    “दो जहाज़ बंदरगाह के बाहर रुके रहे,” उसने ११ मार्च को लिखा। सात बजे तक लहरों की चोटियाँ सफ़ेद हो गईं और चट्टानों के ऊपर से \
    दूर की घंटी सुनाई देने लगी। कोहरा पश्चिम से आया, बहुत नीचे, और उसने आँगन, कुआँ और झंडे का खंभा ढक लिया, इसी क्रम में।\n\n\
    शांत सप्ताह का अपना पन्ना है: मंगलवार, हवा नहीं। बुधवार, हवा नहीं। गुरुवार, छत पर एक चिड़िया और वर्षामापी के पास सोई हुई बिल्ली।\n\n\
    हवा १७ नॉट, तापमान ४ डिग्री, लहरें ढाई मीटर। समय ७:४०।";

/// A language with a sample text.
pub struct Tongue {
    /// Its name in what is kept, and for [`super::language`].
    pub id: &'static str,
    script: &'static str,
    text: &'static str,
}

const fn tongue(id: &'static str, script: &'static str, text: &'static str) -> Tongue {
    Tongue { id, script, text }
}

/// The languages of the sample texts. The first one of a script is the usual one for it.
pub static TONGUES: [Tongue; 8] = [
    tongue("en", "Latin", STORY),
    tongue("de", "Latin", GERMAN),
    tongue("vi", "Latin", VIETNAMESE),
    tongue("el", "Greek", GREEK),
    tongue("ru", "Cyrillic", CYRILLIC),
    tongue("he", "Hebrew", HEBREW),
    tongue("ar", "Arabic", ARABIC),
    tongue("hi", "Devanagari", HINDI),
];

/// A line for each language of the page Languages beside those of [`TONGUES`] in other scripts.
const LINES: [(&str, &str); 11] = [
    ("en", "Fog came in from the west, very low, and took the yard, the well and the flagpole, in that order."),
    ("de", "Vögel über Tönning, Äpfel im Öl, Föhn am Tag; draußen war es plötzlich weiß."),
    ("vi", "Trời đẹp, gió nhẹ từ phía đông, sóng đã lặng và thuyền về bến."),
    ("fr", "L’île était déserte à l’aube, où tout dormait déjà."),
    ("tr", "Yağmur akşama doğru kesildi, gökyüzü açıldı."),
    ("pl", "Wiatr ucichł, żagle łopotały, łódź płynęła dalej."),
    ("cs", "Věž stojí, loď čeká na příliv. Šťastný Tomáš se směje."),
    ("sv", "Vågorna slår mot Väderö hela natten."),
    ("fi", "Yö on tyyni ja taivas kirkas."),
    ("is", "Þórður fór út á sjó."),
    ("pt", "O vento virou à tardinha; não choveu."),
];

/// The story in `script`, if there is one.
pub fn story_in(script: &str) -> Option<&'static str> {
    TONGUES.iter().find(|tongue| tongue.script == script).map(|tongue| tongue.text)
}

/// The language whose sample text is the usual one for `script`.
pub fn usual_in(script: &str) -> Option<&'static str> {
    TONGUES.iter().find(|tongue| tongue.script == script).map(|tongue| tongue.id)
}

/// The languages whose sample text shows in what is `drawn` of the font.
pub fn readable(drawn: &Drawn) -> Vec<&'static str> {
    TONGUES.iter().filter(|tongue| shows(drawn, tongue.text, MOST)).map(|tongue| tongue.id).collect()
}

/// The text a page has at first, for what is `drawn` of the font: the story of its main script, or on Waterfall the first
/// line of it.
pub fn first(doc: &Doc, page: Page, drawn: &Drawn) -> String {
    let story = drawn.main.and_then(story_in).unwrap_or_default();
    if page != Page::Sizes {
        return sample(doc, drawn, story);
    }
    let head = story.split("\n\n").next().unwrap_or_default().replace('\n', " ");
    if shows(drawn, &head, MOST) { head } else { line(&own(doc, drawn)) }
}

/// The sample text of the language `id`.
pub fn sample_in(doc: &Doc, drawn: &Drawn, id: &str) -> String {
    let text = TONGUES.iter().find(|tongue| tongue.id == id).map_or("", |tongue| tongue.text);
    sample(doc, drawn, text)
}

/// `text`, or where the font shows too few of its letters, words of the letters that are drawn.
pub fn sample(doc: &Doc, drawn: &Drawn, text: &str) -> String {
    if shows(drawn, text, MOST) { text.to_string() } else { own(doc, drawn) }
}

/// The page Languages: each language whose letters are there for the most part, with a text. The letters that are missing
/// can be seen in it.
pub fn spoken(drawn: &Drawn) -> Vec<(&'static str, &'static str)> {
    let others = TONGUES.iter().filter(|tongue| tongue.script != "Latin");
    let others = others.filter_map(|tongue| Some((tongue.id, tongue.text.split("\n\n").nth(2)?)));
    LINES.into_iter().chain(others).filter(|(_, text)| shows(drawn, text, (2, 3))).collect()
}

/// The part of `text` that stands for all of it, on one line: of a sample the paragraph after the headline and the first
/// lines; else the first line.
pub fn phrase(text: &str, sample: bool) -> String {
    let body = text.split("\n\n").nth(2).filter(|_| sample);
    let phrase = body.or_else(|| text.lines().find(|line| !line.trim().is_empty())).unwrap_or_default();
    phrase.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The short sentence of a sample on one line, the paragraph after its headline; of a text without paragraphs the first
/// line.
pub fn sentence(sample: &str) -> String {
    let short = sample.split("\n\n").nth(1).filter(|part| !part.trim().is_empty());
    short.map_or_else(|| phrase(sample, false), |part| part.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The first words of `text`, at most `most` characters.
pub fn beginning(text: &str, most: usize) -> String {
    let mut out = String::new();
    let mut long = 0_usize;
    for word in text.split_whitespace() {
        let more = word.chars().count();
        if long > 0 && long.saturating_add(more) > most {
            break;
        }
        if long > 0 {
            out.push(' ');
        }
        out.extend(word.chars().take(most));
        long = long.saturating_add(more).saturating_add(1);
    }
    out
}

/// Whether so many of the letters of `text` are drawn.
fn shows(drawn: &Drawn, text: &str, (part, of): (usize, usize)) -> bool {
    let letters = || text.chars().filter(|c| c.is_alphanumeric());
    let all = letters().count();
    let there = letters().filter(|c| drawn.letters.contains(c)).count();
    all > 0 && there * of >= all * part
}

/// A page of what is drawn, as long as one of the others: words of the letters again and again, each time in another order,
/// and rows of the letters where those make few words. Without letters it has the characters themselves, and rows of them
/// while they are few.
fn own(doc: &Doc, drawn: &Drawn) -> String {
    let marks = |k: Kind| matches!(k, Kind::Mark | Kind::Other);
    let codes = doc.order.entries.iter().filter(|e| !marks(e.kind)).filter_map(|e| e.code).filter_map(char::from_u32);
    let all: Vec<char> = codes.filter(|c| drawn.letters.contains(c) && !c.is_whitespace() && !c.is_control()).take(OWN).collect();
    let mut words = drawn.words.clone();
    let mut page: Vec<String> = Vec::new();
    let mut parts: &[usize] = &PARTS;
    if words.is_empty() {
        page.push(all.iter().take(6).collect());
        if all.len() > 6 {
            page.push(all.iter().collect());
        }
        if all.len() >= FEW {
            return page.join("\n\n");
        }
        words = rows(&all);
        parts = parts.get(2..).unwrap_or_default();
    } else if words.len() < FEW_WORDS {
        let theirs: Vec<char> = all.into_iter().filter(|c| drawn.words.iter().any(|word| word.contains(*c))).collect();
        words.extend(rows(&theirs));
    }
    let mut places = rounds(words.len());
    for count in parts {
        let some: Vec<&str> = places.by_ref().take(*count).filter_map(|at| words.get(at)).map(String::as_str).collect();
        page.push(some.join(" "));
    }
    page.retain(|part| !part.is_empty());
    page.join("\n\n")
}

/// The first words of `text` as one line.
fn line(text: &str) -> String {
    let mut line = String::new();
    let mut long = 0;
    for word in text.split_whitespace() {
        let more = word.chars().count();
        if long >= LINE.0 || (long > 0 && long + more > LINE.1) {
            break;
        }
        if long > 0 {
            line.push(' ');
        }
        line.push_str(word);
        long += more;
    }
    line
}

/// Rows of `letters`, each letter beside itself and beside others.
fn rows(letters: &[char]) -> Vec<String> {
    let twice: Vec<char> = letters.iter().flat_map(|c| [*c, *c]).collect();
    let mut places = rounds(twice.len());
    let lengths = LONG.iter().cycle().take(if letters.is_empty() { 0 } else { ROWS });
    lengths.map(|long| places.by_ref().take(*long).filter_map(|at| twice.get(at)).collect()).collect()
}

/// The numbers below `count` again and again, each round in another order; the first one counts up.
fn rounds(count: usize) -> impl Iterator<Item = usize> {
    // A step that has no divisor in common with `count` comes to every number once.
    let whole = |step: &usize| {
        let (mut a, mut b) = (count, *step);
        while b > 0 {
            (a, b) = (b, a % b);
        }
        a == 1
    };
    let steps: Vec<usize> = (1..=count).filter(whole).take(ORDERS).collect();
    steps.into_iter().cycle().enumerate().flat_map(move |(round, step)| (0..count).map(move |i| (i * step + round) % count))
}

/// Every drawn letter of the alphabet and every figure with words it stands in, those of the main script first: the letter,
/// and the line beside it. A letter that no word of drawn letters holds stands beside itself.
pub fn letters(cx: &PlaceCx<'_>, words: &mut Words) -> Vec<(String, String)> {
    let drawn = words.drawn(cx);
    let plain = cx.view.doc.order.entries.iter().filter(|e| matches!(e.kind, Kind::Upper | Kind::Lower | Kind::Letter | Kind::Figure));
    let mut plain: Vec<char> = plain.filter_map(|e| char::from_u32(e.code?)).filter(|c| drawn.letters.contains(c)).collect();
    plain.sort_by_key(|c| script_of(*c) != drawn.main);
    plain
        .into_iter()
        .take(MAX_LETTERS)
        .map(|c| {
            let list = words.holding(cx, &c.to_string());
            let shown = list.iter().filter(|word| word.chars().all(|c| drawn.letters.contains(&c)));
            let line = shown.take(WORDS_EACH).map(String::as_str).collect::<Vec<_>>().join("  ");
            (c.to_string(), if line.is_empty() { c.to_string().repeat(3) } else { line })
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::places::testing::font_of;

    /// The first text of a page in a font of these characters.
    fn page(page: Page, letters: &str) -> String {
        let mut session = font_of(&letters.chars().map(u32::from).collect::<Vec<u32>>(), &[]);
        let doc = Doc::read(&mut session, None).unwrap();
        let words = Words::default().to_look_at(session.settings(), &doc, None);
        first(&doc, page, &words)
    }

    /// A font at its beginning has a page to read all the same, of what is drawn and nothing else.
    #[test]
    fn a_font_with_few_letters_fills_the_page() {
        for letters in ["H", "HOTEL", "no", "aehnost", "1!", "0123456789", "אבגדה", "กขคง"] {
            let text = page(Page::Text, letters);
            assert!(text.chars().count() > 400, "{letters}: {text}");
            assert!(text.chars().all(|c| c.is_whitespace() || letters.contains(c)), "{letters}: {text}");
            assert!(letters.chars().all(|c| text.contains(c)), "{letters}: {text}");
            assert!((3..=6).contains(&text.split("\n\n").count()), "{letters}: {text}");
            let line = page(Page::Sizes, letters);
            assert!((14..=48).contains(&line.chars().count()) && !line.contains('\n'), "{letters}: {line}");
        }
        assert_eq!(page(Page::Text, ""), "");
    }

    /// The page Languages has the languages the font has letters for, and the list of the sample texts those it can set.
    #[test]
    fn a_font_speaks_the_languages_it_has_letters_for() {
        let of = |text: &str| {
            let mut letters: Vec<u32> = text.chars().filter(|c| c.is_alphanumeric()).map(u32::from).collect();
            letters.sort_unstable();
            letters.dedup();
            let mut session = font_of(&letters, &[]);
            let doc = Doc::read(&mut session, None).unwrap();
            let drawn = Words::default().to_look_at(session.settings(), &doc, None);
            let spoken: Vec<&str> = spoken(&drawn).into_iter().map(|(id, _)| id).collect();
            (readable(&drawn), spoken)
        };
        let (reads, spoken) = of(GREEK);
        assert_eq!((reads, spoken), (vec!["el"], vec!["el"]));
        let (reads, spoken) = of(&format!("{STORY}{GERMAN}{HEBREW}"));
        assert!(reads.starts_with(&["en", "de"]) && reads.contains(&"he") && !reads.contains(&"ru"), "{reads:?}");
        assert!(["en", "de", "fr", "he"].iter().all(|id| spoken.contains(id)) && !spoken.contains(&"ar"), "{spoken:?}");
    }

    #[test]
    fn a_phrase_is_one_line_and_ends_with_a_word() {
        assert!(phrase(STORY, true).starts_with("“Two ships"));
        assert_eq!((phrase("\nnoh  hon\n\no\n\nh", false), phrase("noh", true)), ("noh hon".to_string(), "noh".to_string()));
        assert_eq!((beginning("noh hon ooo", 8), beginning("nohhon", 3)), ("noh hon".to_string(), "noh".to_string()));
    }

    /// The sentence of a sample is short, and its beginning is good to read where a row ends within it: it opens no quotation.
    #[test]
    fn a_sample_has_a_short_sentence_after_its_headline() {
        assert!(sentence(STORY).starts_with("Yvonne Tall") && sentence(STORY).ends_with("third hour."));
        for tongue in &TONGUES {
            let short = sentence(tongue.text);
            assert!((12..=120).contains(&short.chars().count()) && !short.contains(['\n', '“', '«', '„']), "{}: {short}", tongue.id);
        }
        assert_eq!((sentence("noh  hon"), sentence("")), ("noh hon".to_string(), String::new()));
    }

    #[test]
    fn every_round_has_each_number_once_and_begins_elsewhere() {
        for count in [1, 2, 5, 12] {
            let all: Vec<usize> = rounds(count).take(3 * count).collect();
            for round in all.chunks(count) {
                assert_eq!(round.iter().copied().collect::<HashSet<_>>(), (0..count).collect(), "{count}");
            }
            assert!(count < 5 || all.chunks(count).collect::<HashSet<_>>().len() == 3, "{all:?}");
        }
        assert_eq!(rounds(0).next(), None);
    }
}
