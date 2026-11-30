//! Движок Glyph: подготовка скана → разрезание → эталоны букв → слова.

use glyph_core::{Rect, Result, Word};

use crate::classify::{Choice, Features, Templates};
use crate::dict::{Lang, Lexicon};
use crate::segment::{segment, Bbox, Params};
use crate::{Image, Line, OcrEngine};

/// Сколько лучших символов держать для каждой буквы.
const TOP_N: usize = 10;
/// Расстояние, при котором уверенность падает до нуля.
const DIST_ZERO_CONF: f32 = 0.25;

#[derive(Default)]
pub struct TemplateEngine {
    pub params: Params,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Script {
    Cyrillic,
    Latin,
}

fn script(c: char) -> Option<Script> {
    match c {
        '\u{0400}'..='\u{04FF}' => Some(Script::Cyrillic),
        c if c.is_ascii_alphabetic() => Some(Script::Latin),
        _ => None,
    }
}

/// Буквы, одинаковые на вид в кириллице и латинице.
const HOMOGLYPHS: &str = "аaеeоoрpсcуyхxіiАAВBЕEКKМMНHОOРPСCТTХXІI";

fn is_homoglyph(c: char) -> bool {
    HOMOGLYPHS.contains(c)
}

/// Распознанная буква: варианты от лучшего.
struct GlyphGuess {
    choices: Vec<Choice>,
}

struct WordGuess {
    bbox: Bbox,
    /// x-высота строки.
    xh: f32,
    glyphs: Vec<GlyphGuess>,
}

/// Письменность слова по буквам, которые не путаются между алфавитами.
fn word_script(w: &WordGuess) -> Option<Script> {
    let (mut cyr, mut lat) = (0, 0);
    for g in &w.glyphs {
        let c = g.choices[0].ch;
        if is_homoglyph(c) {
            continue;
        }
        match script(c) {
            Some(Script::Cyrillic) => cyr += 1,
            Some(Script::Latin) => lat += 1,
            None => {}
        }
    }
    match cyr.cmp(&lat) {
        std::cmp::Ordering::Greater => Some(Script::Cyrillic),
        std::cmp::Ordering::Less => Some(Script::Latin),
        std::cmp::Ordering::Equal => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Case {
    /// все строчные
    Lower,
    /// первая заглавная
    Title,
    /// все заглавные
    Upper,
}

/// Гипотеза о слове: буквы одной письменности и одного регистрового
/// образца или число (только цифры и знаки).
#[derive(Debug, Clone, Copy)]
enum Hyp {
    Letters(Script, Case),
    Number,
}

/// Знак препинания между буквами («l» → «!» посреди слова).
const PUNCT_INSIDE: f32 = 0.03;
/// Знаки, обычные и внутри слова.
const WORD_INNER: &str = "-–'’./";

/// Цифра в буквенном слове («А4», «58-B») возможна, но чуть дороже.
const DIGIT_IN_WORD: f32 = 0.02;
/// Письменность не та, что у строки (для слов из одинаковых на вид букв).
const OTHER_SCRIPT: f32 = 0.01;
/// Слово с заглавной и слово из заглавных чуть менее вероятны, чем из
/// строчных: при ничьей «l»/«I» по форме побеждает «later», а не «Iater».
const TITLE_PRIOR: f32 = 0.025;
const UPPER_PRIOR: f32 = 0.03;
/// У буквы нет ни одного подходящего гипотезе варианта.
const NO_FIT: f32 = 0.15;

/// Подходит ли символ гипотезе на месте `pos` (`first` — место первой
/// буквы слова); вторая часть — доплата.
fn fits(c: char, pos: usize, first: usize, last: usize, h: Hyp) -> Option<f32> {
    if c.is_ascii_digit() {
        return Some(match h {
            Hyp::Number => 0.0,
            Hyp::Letters(..) => DIGIT_IN_WORD,
        });
    }
    if !c.is_alphabetic() {
        let inside = pos > first && pos < last && !WORD_INNER.contains(c);
        return Some(if inside { PUNCT_INSIDE } else { 0.0 });
    }
    let Hyp::Letters(sc, case) = h else {
        return None;
    };
    if script(c) != Some(sc) {
        return None;
    }
    let upper = match case {
        Case::Lower => false,
        Case::Upper => true,
        Case::Title => pos == first,
    };
    (c.is_uppercase() == upper).then_some(0.0)
}

/// Текст слова и уверенность. Перебираются гипотезы (письменность ×
/// регистр, число), в каждой у буквы берётся лучший подходящий вариант;
/// побеждает гипотеза с наименьшей суммой. Так «wIll» читается как
/// «will», «2О26» — как «2026», «рaбота» — как «работа».
fn decode_word(
    w: &WordGuess,
    line_script: Option<Script>,
    speller: Option<&Speller>,
) -> (String, f32) {
    let first = w
        .glyphs
        .iter()
        .position(|g| g.choices[0].ch.is_alphanumeric())
        .unwrap_or(0);
    let last = w
        .glyphs
        .iter()
        .rposition(|g| g.choices[0].ch.is_alphanumeric())
        .unwrap_or(0);
    let letters = w
        .glyphs
        .iter()
        .filter(|g| g.choices[0].ch.is_alphabetic())
        .count();
    let mut hyps = vec![Hyp::Number];
    for sc in [Script::Cyrillic, Script::Latin] {
        for case in [Case::Lower, Case::Title, Case::Upper] {
            hyps.push(Hyp::Letters(sc, case));
        }
    }

    // Для каждой гипотезы — подходящие варианты каждой буквы с ценой,
    // от лучшего, и лучшее прочтение без словаря.
    let plans: Vec<Plan> = hyps
        .into_iter()
        .map(|h| {
            let mut prior = match (h, line_script) {
                (Hyp::Letters(sc, _), Some(ls)) if sc != ls => OTHER_SCRIPT,
                _ => 0.0,
            };
            if letters > 1 {
                prior += match h {
                    Hyp::Letters(_, Case::Title) => TITLE_PRIOR,
                    Hyp::Letters(_, Case::Upper) => UPPER_PRIOR,
                    _ => 0.0,
                };
            }
            let options: Vec<Vec<(f32, Choice)>> = w
                .glyphs
                .iter()
                .enumerate()
                .map(|(pos, g)| {
                    // Цифра в начале слова вплотную перед буквой («3айцева»)
                    // почти всегда не цифра.
                    let leads = matches!(h, Hyp::Letters(..))
                        && pos == first
                        && w.glyphs
                            .get(pos + 1)
                            .is_some_and(|n| n.choices[0].ch.is_alphabetic());
                    let mut o: Vec<(f32, Choice)> = g
                        .choices
                        .iter()
                        .filter_map(|c| {
                            fits(c.ch, pos, first, last, h).map(|extra| {
                                let lead = if leads && c.ch.is_ascii_digit() {
                                    DIGIT_LEADS
                                } else {
                                    0.0
                                };
                                (c.dist + extra + lead, *c)
                            })
                        })
                        .collect();
                    o.sort_by(|a, b| a.0.total_cmp(&b.0));
                    if o.is_empty() {
                        o.push((g.choices[0].dist + NO_FIT, g.choices[0]));
                    }
                    o
                })
                .collect();
            let cost = prior + options.iter().map(|o| o[0].0).sum::<f32>();
            Plan {
                hyp: h,
                prior,
                options,
                cost,
            }
        })
        .collect();
    let plain = plans
        .iter()
        .min_by(|a, b| a.cost.total_cmp(&b.cost))
        .expect("гипотезы есть");
    let mut best: (f32, Vec<Choice>) = (plain.cost, plain.options.iter().map(|o| o[0].1).collect());

    // Словарь: если лучшее прочтение не слово, среди близких вариантов в
    // гипотезах, не намного хуже лучшей, ищется словарное.
    // Числа тоже «слова»: «30» против «ЗО».
    if let Some(sp) = speller {
        let text: String = best.1.iter().map(|c| c.ch).collect();
        if sp.is_word(&text, first, last) {
            best.0 -= DICT_BONUS;
        } else {
            for p in plans.iter().filter(|p| p.cost <= plain.cost + DICT_BONUS) {
                // Одиночные буквы есть в словарях почти все («r», «в»):
                // для них словарь решает только внутри письменности строки.
                if let (Hyp::Letters(sc, _), Some(ls)) = (p.hyp, line_script) {
                    if letters == 1 && sc != ls {
                        continue;
                    }
                }
                if let Some((cost, picks)) = sp.search(p, first, last) {
                    let cost = cost + p.prior - DICT_BONUS;
                    if cost < best.0 {
                        best = (cost, picks);
                    }
                }
            }
            if best.0 > plain.cost - DICT_BONUS {
                // Словарного прочтения по буквам нет — может быть, буква
                // распалась или слиплась («суммь!» → «суммы»).
                if let Some(fixed) = sp.repair(&text) {
                    let picks: Vec<Choice> = fixed
                        .chars()
                        .map(|ch| Choice {
                            ch,
                            dist: DIST_ZERO_CONF / 2.0,
                            face: best.1[0].face,
                        })
                        .collect();
                    best = (plain.cost - DICT_BONUS, picks);
                }
            }
        }
    }

    let picks = best.1;
    let worst = picks.iter().map(|c| c.dist).fold(0f32, f32::max);
    (
        picks.iter().map(|c| c.ch).collect(),
        (1.0 - worst / DIST_ZERO_CONF).clamp(0.0, 1.0),
    )
}

/// Гипотеза о слове с вариантами каждой буквы (цена, вариант) от лучшего.
struct Plan {
    hyp: Hyp,
    prior: f32,
    options: Vec<Vec<(f32, Choice)>>,
    cost: f32,
}

/// Скидка словарному слову: столько суммарного расстояния можно
/// уступить, чтобы прочтение стало словарным («3елений» → «Зелений»).
const DICT_BONUS: f32 = 0.05;
/// Доплата за цифру в начале слова перед буквой.
const DIGIT_LEADS: f32 = 0.05;
/// Частые ошибки разрезания: что прочитано → что могло быть.
const REPAIRS: &[(&str, &str)] = &[
    ("ь!", "ы"),
    ("ьI", "ы"),
    ("ьl", "ы"),
    ("ьі", "ы"),
    ("ь|", "ы"),
    ("Ь!", "Ы"),
    ("ЬI", "Ы"),
    ("ЬІ", "Ы"),
    ("н1", "ш"),
    ("нI", "ш"),
    ("гг", "т"),
    ("rn", "m"),
    ("cl", "d"),
    ("h", "li"),
    ("m", "rn"),
];
/// Вариант буквы для перебора не дальше этого от её лучшего варианта.
const ALT_DELTA: f32 = 0.06;
/// Вариантов буквы в переборе и ширина луча.
const ALT_PER_GLYPH: usize = 4;
const BEAM: usize = 48;

/// Число: цифры и знаки внутри чисел («0,1», «14/26», «+44»).
fn is_number(s: &str) -> bool {
    s.chars().any(|c| c.is_ascii_digit())
        && s.chars()
            .all(|c| c.is_ascii_digit() || ".,:/%+".contains(c))
}

/// Проверка слов по словарям языков страницы.
struct Speller {
    lex: &'static Lexicon,
    langs: Vec<Lang>,
}

impl Speller {
    /// Слово ли `text`: знаки по краям (до `first` и после `last`) не в
    /// счёт, части через дефис проверяются по отдельности, числа — слова.
    fn is_word(&self, text: &str, first: usize, last: usize) -> bool {
        let core: String = text.chars().skip(first).take(last + 1 - first).collect();
        let cyr = core.chars().any(|c| script(c) == Some(Script::Cyrillic));
        core.split(['-', '–']).all(|part| {
            !part.is_empty()
                && (is_number(part)
                    || self
                        .langs
                        .iter()
                        .any(|&l| l.cyrillic() == cyr && self.lex.check(l, part)))
        })
    }

    /// Слово целиком: края — первая и последняя буква или цифра.
    fn is_word_text(&self, text: &str) -> bool {
        let cs: Vec<char> = text.chars().collect();
        let Some(first) = cs.iter().position(|c| c.is_alphanumeric()) else {
            return false;
        };
        let last = cs
            .iter()
            .rposition(|c| c.is_alphanumeric())
            .unwrap_or(first);
        self.is_word(text, first, last)
    }

    /// Починить частую ошибку разрезания так, чтобы вышло слово: одна
    /// замена или все замены одного вида.
    fn repair(&self, text: &str) -> Option<String> {
        for (from, to) in REPAIRS {
            let all = text.replace(from, to);
            if all == text {
                continue;
            }
            if self.is_word_text(&all) {
                return Some(all);
            }
            for (at, _) in text.match_indices(from) {
                let one = format!("{}{to}{}", &text[..at], &text[at + from.len()..]);
                if self.is_word_text(&one) {
                    return Some(one);
                }
            }
        }
        None
    }

    /// Самое дешёвое словарное прочтение в гипотезе: перебор лучом по
    /// близким вариантам букв.
    fn search(&self, p: &Plan, first: usize, last: usize) -> Option<(f32, Vec<Choice>)> {
        let mut beam: Vec<(f32, Vec<Choice>)> = vec![(0.0, Vec::new())];
        for o in &p.options {
            let top = o[0].0;
            let mut next = Vec::with_capacity(beam.len() * ALT_PER_GLYPH);
            for (cost, picks) in &beam {
                for &(d, c) in o
                    .iter()
                    .take(ALT_PER_GLYPH)
                    .filter(|x| x.0 <= top + ALT_DELTA)
                {
                    let mut v = picks.clone();
                    v.push(c);
                    next.push((cost + d, v));
                }
            }
            next.sort_by(|a, b| a.0.total_cmp(&b.0));
            next.truncate(BEAM);
            beam = next;
        }
        beam.into_iter().find(|(_, picks)| {
            let text: String = picks.iter().map(|c| c.ch).collect();
            self.is_word(&text, first, last)
        })
    }
}

/// Буква дальше этого от эталона — подозрительная: для неё пробуются
/// разрезы (слипшиеся буквы) и склейки с соседями («ы», кавычки).
const SUSPECT: f32 = 0.035;
/// Плата за каждую букву ответа: при равенстве лучше меньше букв.
const PER_CHAR: f32 = 0.01;
/// Узкие кандидаты (палочки) тоже подозрительные: «ы» на размытой
/// странице распадается на «ь» и палочку, которая похожа на «l» и «!».
const NARROW: f32 = 0.3;
/// Склейка соседних букв не шире этого (доли x-высоты).
const MAX_JOIN_W: f32 = 2.0;
/// Самый длинный кусок перебора, в атомах.
const MAX_SPAN: usize = 5;

/// Атом слова: буква-кандидат целиком или её часть между разрезами.
struct Atom {
    glyph: usize,
    x0: u32,
    x1: u32,
}

/// Прочитать слово: каждая буква-кандидат узнаётся целиком; у
/// подозрительных пробуются части между местами разреза и склейки с
/// соседями. Лучшее разбиение — с наименьшей суммой расстояний,
/// взвешенных шириной куска (широкая ошибка дороже узкой).
fn read_word(
    labels: &crate::components::Labels,
    w: &crate::segment::Word,
    baseline: f32,
    xh: f32,
    t: &Templates,
) -> Vec<GlyphGuess> {
    let gs = &w.glyphs;
    let whole: Vec<Option<GlyphGuess>> = gs
        .iter()
        .map(|g| {
            let feat = Features::of_glyph(labels, &g.comps, g.bbox, baseline, xh);
            let choices = t.classify(&feat, TOP_N, None);
            (!choices.is_empty()).then_some(GlyphGuess { choices })
        })
        .collect();
    let suspect: Vec<bool> = whole
        .iter()
        .zip(gs)
        .map(|(g, glyph)| {
            g.as_ref().is_none_or(|g| g.choices[0].dist > SUSPECT)
                || (glyph.bbox.width() as f32) < NARROW * xh
        })
        .collect();
    if !suspect.iter().any(|&s| s) {
        return whole.into_iter().flatten().collect();
    }

    let mut atoms: Vec<Atom> = Vec::new();
    for (gi, g) in gs.iter().enumerate() {
        let mut cuts: Vec<u32> = if suspect[gi] {
            g.cuts.clone()
        } else {
            Vec::new()
        };
        cuts.sort_unstable();
        let mut x0 = g.bbox.x0;
        for c in cuts {
            atoms.push(Atom {
                glyph: gi,
                x0,
                x1: c,
            });
            x0 = c + 1;
        }
        atoms.push(Atom {
            glyph: gi,
            x0,
            x1: g.bbox.x1,
        });
    }
    let first_atom = |gi: usize| atoms.iter().position(|a| a.glyph == gi);
    let last_atom = |gi: usize| atoms.iter().rposition(|a| a.glyph == gi);

    let n = atoms.len();
    // best[j] — (стоимость, начало последнего куска, ответ по нему).
    let mut best: Vec<Option<(f32, usize, Option<GlyphGuess>)>> = (0..=n).map(|_| None).collect();
    best[0] = Some((0.0, 0, None));
    let mut whole = whole;
    for j in 1..=n {
        for i in j.saturating_sub(MAX_SPAN)..j {
            let Some(prev) = best[i].as_ref().map(|b| b.0) else {
                continue;
            };
            let (ga, gb) = (atoms[i].glyph, atoms[j - 1].glyph);
            let starts = first_atom(ga) == Some(i);
            let ends = last_atom(gb) == Some(j - 1);
            let guess = if ga == gb && starts && ends {
                // Буква целиком — уже узнана (такой кусок ровно один).
                match whole[ga].take() {
                    Some(g) => Some(g),
                    None => continue,
                }
            } else {
                let allowed = if ga == gb {
                    suspect[ga]
                } else {
                    // Склейка: только целые буквы, хотя бы одна подозрительная.
                    starts
                        && ends
                        && (ga..=gb).any(|k| suspect[k])
                        && ((gs[gb].bbox.x1 - gs[ga].bbox.x0 + 1) as f32) <= MAX_JOIN_W * xh
                };
                if !allowed {
                    continue;
                }
                let parts: Vec<(&[usize], Bbox)> = atoms[i..j]
                    .iter()
                    .map(|a| {
                        let g = &gs[a.glyph];
                        let b = Bbox {
                            x0: a.x0,
                            x1: a.x1,
                            ..g.bbox
                        };
                        (g.comps.as_slice(), b)
                    })
                    .collect();
                let Some(feat) = Features::of_region(labels, &parts, baseline, xh) else {
                    continue;
                };
                let choices = t.classify(&feat, TOP_N, None);
                if choices.is_empty() {
                    continue;
                }
                Some(GlyphGuess { choices })
            };
            let g = guess.expect("ответ есть");
            let width = (atoms[j - 1].x1 - atoms[i].x0 + 1) as f32 / xh;
            let cost = prev + g.choices[0].dist * width + PER_CHAR;
            if best[j].as_ref().is_none_or(|b| cost < b.0) {
                best[j] = Some((cost, i, Some(g)));
            }
        }
    }
    // Восстановить путь.
    let mut out = Vec::new();
    let mut j = n;
    while j > 0 {
        let Some((_, i, g)) = best[j].take() else {
            break;
        };
        out.extend(g);
        j = i;
    }
    out.reverse();
    out
}

/// Языки страницы: английский всегда, из русского и украинского — тот,
/// чьих слов среди прочтений без словаря заметно больше (иначе оба).
/// «З» есть в украинском, но не в русском: в русском тексте «3 марта»
/// не станет «З марта».
fn page_langs(
    lex: &'static Lexicon,
    lines: &[(Bbox, Vec<WordGuess>)],
    page_script: Option<Script>,
) -> Vec<Lang> {
    let (mut ru, mut uk) = (0usize, 0usize);
    for w in lines.iter().flat_map(|(_, ws)| ws) {
        let (text, _) = decode_word(w, page_script, None);
        let core: String = text.chars().filter(|c| c.is_alphabetic()).collect();
        let cyr = core.chars().next().and_then(script) == Some(Script::Cyrillic);
        if !cyr || core.chars().count() < 3 {
            continue;
        }
        ru += usize::from(lex.check(Lang::Ru, &core));
        uk += usize::from(lex.check(Lang::Uk, &core));
    }
    let mut langs = vec![Lang::En];
    if ru * 2 >= uk * 3 {
        langs.push(Lang::Ru);
    } else if uk * 2 >= ru * 3 {
        langs.push(Lang::Uk);
    } else {
        langs.extend([Lang::Ru, Lang::Uk]);
    }
    langs.retain(|l| lex.langs().any(|x| x == *l));
    langs
}

/// Наибольший промежуток внутри числа, доли x-высоты.
const NUMBER_GAP: f32 = 0.5;

/// Продолжает ли `b` число, на котором кончается `a`: «0,» + «1», «20» + «19».
fn joins_number(a: &str, b: &str) -> bool {
    let mut tail = a.chars().rev();
    let ends = match tail.next() {
        Some(c) if c.is_ascii_digit() => true,
        Some(',' | '.') => tail.next().is_some_and(|c| c.is_ascii_digit()),
        _ => false,
    };
    ends && b.chars().next().is_some_and(|c| c.is_ascii_digit())
}

fn rect(b: Bbox) -> Rect {
    Rect {
        x: b.x0 as f32,
        y: b.y0 as f32,
        w: b.width() as f32,
        h: b.height() as f32,
    }
}

impl OcrEngine for TemplateEngine {
    fn name(&self) -> &'static str {
        "glyph"
    }

    fn lines(&self, page: &Image) -> Result<Vec<Line>> {
        let prepared = crate::prep::prepare(page);
        let seg = segment(&prepared.ink, self.params);
        let templates = Templates::get();

        // Сначала все буквы, потом письменность: короткие слова («с», «о»)
        // берут её у строки, строки без своей — у страницы.
        let read_line = |l: &crate::segment::TextLine| {
            let words: Vec<WordGuess> = l
                .words
                .iter()
                .map(|w| WordGuess {
                    bbox: w.bbox,
                    xh: l.x_height,
                    glyphs: read_word(&seg.labels, w, l.baseline, l.x_height, templates),
                })
                .filter(|w| !w.glyphs.is_empty())
                .collect();
            (l.bbox, words)
        };
        // Строки независимы — читаются на всех ядрах.
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        let chunk = seg.lines.len().div_ceil(threads).max(1);
        let lines: Vec<(Bbox, Vec<WordGuess>)> = std::thread::scope(|s| {
            let jobs: Vec<_> = seg
                .lines
                .chunks(chunk)
                .map(|part| s.spawn(move || part.iter().map(read_line).collect::<Vec<_>>()))
                .collect();
            jobs.into_iter()
                .flat_map(|j| j.join().expect("поток распознавания"))
                .collect()
        });

        let majority = |scripts: &mut dyn Iterator<Item = Option<Script>>| {
            let (mut c, mut l) = (0, 0);
            for s in scripts.flatten() {
                match s {
                    Script::Cyrillic => c += 1,
                    Script::Latin => l += 1,
                }
            }
            match c.cmp(&l) {
                std::cmp::Ordering::Greater => Some(Script::Cyrillic),
                std::cmp::Ordering::Less => Some(Script::Latin),
                std::cmp::Ordering::Equal => None,
            }
        };
        let page_script =
            majority(&mut lines.iter().flat_map(|(_, ws)| ws.iter().map(word_script)));

        let speller = Lexicon::get().map(|lex| Speller {
            lex,
            langs: page_langs(lex, &lines, page_script),
        });

        Ok(lines
            .into_iter()
            .filter(|(_, ws)| !ws.is_empty())
            .map(|(bbox, ws)| {
                let line_script = majority(&mut ws.iter().map(word_script)).or(page_script);
                let mut words: Vec<Word> = Vec::new();
                let mut prev: Option<&WordGuess> = None;
                for w in &ws {
                    let (text, confidence) = decode_word(w, line_script, speller.as_ref());
                    // Число, разорванное узким промежутком: «0,1», «2019»
                    // (у «1» широкие поля, промежуток похож на пробел).
                    if let (Some(p), Some(last)) = (prev, words.last_mut()) {
                        let gap = w.bbox.x0 as f32 - p.bbox.x1 as f32 - 1.0;
                        if gap < NUMBER_GAP * w.xh && joins_number(&last.text, &text) {
                            last.text.push_str(&text);
                            last.confidence = last.confidence.min(confidence);
                            last.bbox = Some(rect(p.bbox.union(w.bbox)));
                            prev = Some(w);
                            continue;
                        }
                    }
                    words.push(Word {
                        text,
                        confidence,
                        bbox: Some(rect(w.bbox)),
                    });
                    prev = Some(w);
                }
                let text = words
                    .iter()
                    .map(|w| w.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                let confidence =
                    words.iter().map(|w| w.confidence).sum::<f32>() / words.len() as f32;
                let r = rect(bbox);
                Line {
                    text,
                    confidence,
                    x: r.x,
                    y: r.y,
                    w: r.w,
                    h: r.h,
                    words,
                }
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speller(langs: &[Lang]) -> Speller {
        Speller {
            lex: Lexicon::get().expect("словари в assets/dict"),
            langs: langs.to_vec(),
        }
    }

    #[test]
    fn words_numbers_and_edges() {
        let sp = speller(&[Lang::En, Lang::Ru]);
        assert!(sp.is_word_text("«договор»,"));
        assert!(sp.is_word_text("24-month"));
        assert!(sp.is_word_text("0,1"));
        assert!(sp.is_word_text("14/26"));
        assert!(!sp.is_word_text("3айцева"));
        assert!(!sp.is_word_text("З"), "в русском нет слова «з»");
        assert!(speller(&[Lang::Uk]).is_word_text("З"));
    }

    #[test]
    fn repairs_split_and_merged_letters() {
        let sp = speller(&[Lang::En, Lang::Ru]);
        assert_eq!(sp.repair("суммь!").as_deref(), Some("суммы"));
        assert_eq!(sp.repair("Спорь!").as_deref(), Some("Споры"));
        assert_eq!(sp.repair("дальнейн1ем").as_deref(), Some("дальнейшем"));
        assert_eq!(sp.repair("qzxw"), None, "чинить нечего");
    }
}
