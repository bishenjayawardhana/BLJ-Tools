//! Fast, allocation-light fuzzy subsequence matcher with prefix & word-boundary bonuses.

/// Returns a relevance score (higher is better), or `None` if `query` does not match `candidate`.
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<i32> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let c = candidate.to_lowercase();

    // Exact or prefix match gets highest priority
    if c == q {
        return Some(1000);
    }
    if c.starts_with(&q) {
        return Some(850 - (c.len() as i32 - q.len() as i32).min(100));
    }
    if let Some(idx) = c.find(&q) {
        // Substring match (bonus if starting at word boundary)
        let boundary = idx == 0 || !c.as_bytes()[idx - 1].is_ascii_alphanumeric();
        return Some(if boundary { 720 } else { 620 } - (idx as i32).min(80));
    }

    // Subsequence fuzzy match
    let q_chars: Vec<char> = q.chars().collect();
    let c_chars: Vec<char> = c.chars().collect();
    let mut qi = 0;
    let mut score = 400_i32;
    let mut last_match: Option<usize> = None;

    for (ci, &ch) in c_chars.iter().enumerate() {
        if qi < q_chars.len() && ch == q_chars[qi] {
            if let Some(prev) = last_match {
                if ci == prev + 1 {
                    score += 18; // consecutive match bonus
                } else {
                    score -= ((ci - prev) as i32).min(12);
                }
            } else {
                score -= (ci as i32).min(30);
            }
            if ci == 0 || !c_chars[ci - 1].is_alphanumeric() {
                score += 24; // word-start bonus (e.g. "vsc" -> "Visual Studio Code")
            }
            last_match = Some(ci);
            qi += 1;
        }
    }

    if qi == q_chars.len() {
        Some(score.max(1))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_exact_and_prefix_above_subsequence() {
        let s_exact = fuzzy_score("chrome", "Chrome").unwrap();
        let s_prefix = fuzzy_score("chr", "Chrome").unwrap();
        let s_word = fuzzy_score("vsc", "Visual Studio Code").unwrap();
        assert!(s_exact > s_prefix);
        assert!(s_prefix > s_word);
        assert!(fuzzy_score("xyz", "Chrome").is_none());
    }
}
