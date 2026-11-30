//! Доля ошибок распознавания.
//!
//! CER — расстояние Левенштейна по символам, делённое на длину правильного
//! текста: 0.02 значит 2 ошибки на 100 букв. WER — то же по словам.
//! Перед сравнением пробелы и переводы строк сводятся к одному пробелу:
//! вёрстку оцениваем отдельно, здесь только текст.

/// Свести все пробельные символы к одиночным пробелам.
pub fn normalize(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn levenshtein<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, x) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(x != y);
            cur[j + 1] = sub.min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Доля ошибок по символам (может быть больше 1, если ответ длиннее правды).
pub fn cer(truth: &str, got: &str) -> f64 {
    let t: Vec<char> = normalize(truth).chars().collect();
    let g: Vec<char> = normalize(got).chars().collect();
    if t.is_empty() {
        return if g.is_empty() { 0.0 } else { 1.0 };
    }
    levenshtein(&t, &g) as f64 / t.len() as f64
}

/// Доля ошибок по словам.
pub fn wer(truth: &str, got: &str) -> f64 {
    let t: Vec<&str> = truth.split_whitespace().collect();
    let g: Vec<&str> = got.split_whitespace().collect();
    if t.is_empty() {
        return if g.is_empty() { 0.0 } else { 1.0 };
    }
    levenshtein(&t, &g) as f64 / t.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_rates() {
        assert_eq!(cer("абв", "абв"), 0.0);
        assert!((cer("абвг", "абдг") - 0.25).abs() < 1e-9);
        assert_eq!(cer("абв", ""), 1.0);
        // переносы строк и двойные пробелы не считаются ошибкой
        assert_eq!(cer("один  два\nтри", "один два три"), 0.0);
        assert!((wer("раз два три четыре", "раз дво три четыре") - 0.25).abs() < 1e-9);
    }
}
