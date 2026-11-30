//! Движок Glyph: подготовка скана → разрезание → эталоны букв → слова.

use glyph_core::{Rect, Result, Word};

use crate::classify::{Choice, Features, Templates};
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
fn decode_word(w: &WordGuess, line_script: Option<Script>) -> (String, f32) {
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
    let mut best: Option<(f32, Vec<Choice>)> = None;
    for h in hyps {
        let mut cost = match (h, line_script) {
            (Hyp::Letters(sc, _), Some(ls)) if sc != ls => OTHER_SCRIPT,
            _ => 0.0,
        };
        if letters > 1 {
            cost += match h {
                Hyp::Letters(_, Case::Title) => TITLE_PRIOR,
                Hyp::Letters(_, Case::Upper) => UPPER_PRIOR,
                _ => 0.0,
            };
        }
        let mut picks = Vec::with_capacity(w.glyphs.len());
        for (pos, g) in w.glyphs.iter().enumerate() {
            let fit = g
                .choices
                .iter()
                .filter_map(|c| fits(c.ch, pos, first, last, h).map(|extra| (c.dist + extra, *c)))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            match fit {
                Some((d, c)) => {
                    cost += d;
                    picks.push(c);
                }
                None => {
                    cost += g.choices[0].dist + NO_FIT;
                    picks.push(g.choices[0]);
                }
            }
        }
        if best.as_ref().is_none_or(|b| cost < b.0) {
            best = Some((cost, picks));
        }
    }
    let picks = best.map(|b| b.1).unwrap_or_default();
    let worst = picks.iter().map(|c| c.dist).fold(0f32, f32::max);
    (
        picks.iter().map(|c| c.ch).collect(),
        (1.0 - worst / DIST_ZERO_CONF).clamp(0.0, 1.0),
    )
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

        Ok(lines
            .into_iter()
            .filter(|(_, ws)| !ws.is_empty())
            .map(|(bbox, ws)| {
                let line_script = majority(&mut ws.iter().map(word_script)).or(page_script);
                let mut words: Vec<Word> = Vec::new();
                let mut prev: Option<&WordGuess> = None;
                for w in &ws {
                    let (text, confidence) = decode_word(w, line_script);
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
