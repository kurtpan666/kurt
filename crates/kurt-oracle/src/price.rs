//! What requests cost, from the list prices of the models.

use serde::Serialize;

/// US dollars for a million tokens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Price {
    /// Text that the model reads.
    pub input: f64,
    /// Text that it reads and that is kept for a next request.
    pub stored: f64,
    /// Text that was kept.
    pub reused: f64,
    /// What the model writes, its thinking included.
    pub output: f64,
}

/// The list price of a model, for those that Kurt knows (December 2026).
pub fn of(model: &str) -> Option<Price> {
    let price = |input: f64, reused: f64, output: f64| Price { input, stored: 2.0 * input, reused, output };
    // A name can end with the date of a version: `claude-haiku-4-5-20251001`.
    let name = match model.rsplit_once('-') {
        Some((name, date)) if date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => model,
    };
    Some(match name {
        "claude-opus-5-6" | "claude-opus-5-5" => price(4.0, 0.20, 20.0),
        "claude-opus-5" | "claude-opus-4-8" | "claude-opus-4-7" | "claude-opus-4-6" => price(5.0, 0.50, 25.0),
        "claude-fable-5-2" => price(8.0, 0.20, 40.0),
        "claude-fable-5-1" => price(10.0, 0.25, 50.0),
        "claude-sonnet-5-6" | "claude-sonnet-5-5" => price(2.0, 0.10, 10.0),
        _ => return None,
    })
}

/// What was used and what it cost.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Bill {
    /// The models that worked, each once.
    pub models: Vec<String>,
    pub input: i64,
    pub output: i64,
    /// In US dollars at list prices; nothing if Kurt does not know the price
    /// of one of the models.
    pub dollars: Option<f64>,
}

impl Bill {
    /// Adds one attempt of a model: tokens read, stored, reused and written.
    pub(crate) fn add(&mut self, model: &str, [input, stored, reused, output]: [i64; 4]) {
        let million = |tokens: i64, price: f64| tokens as f64 * price / 1e6;
        let cost = of(model).map(|p| {
            million(input, p.input) + million(stored, p.stored) + million(reused, p.reused) + million(output, p.output)
        });
        self.dollars = match (self.models.is_empty(), self.dollars, cost) {
            (true, _, cost) => cost,
            (false, Some(sum), Some(cost)) => Some(sum + cost),
            _ => None,
        };
        self.input += input + stored + reused;
        self.output += output;
        if !self.models.iter().any(|m| m == model) {
            self.models.push(model.to_string());
        }
    }

    pub(crate) fn merge(&mut self, other: Bill) {
        if other.models.is_empty() {
            return;
        }
        self.dollars = match (self.models.is_empty(), self.dollars, other.dollars) {
            (true, _, cost) => cost,
            (false, Some(sum), Some(cost)) => Some(sum + cost),
            _ => None,
        };
        self.input += other.input;
        self.output += other.output;
        for m in other.models {
            if !self.models.contains(&m) {
                self.models.push(m);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bill_adds_up_at_list_prices() {
        let mut b = Bill::default();
        b.add("claude-opus-5-6", [100_000, 0, 0, 10_000]);
        assert!((b.dollars.unwrap() - 0.6).abs() < 1e-9);
        // A model that was asked to go on where the first one declined.
        b.add("claude-opus-4-8", [100_000, 0, 0, 10_000]);
        assert!((b.dollars.unwrap() - 1.35).abs() < 1e-9);
        assert_eq!((b.input, b.output, b.models.len()), (200_000, 20_000, 2));
        let mut sum = Bill::default();
        sum.merge(b.clone());
        sum.merge(Bill::default());
        assert_eq!(sum, b);
        // Without the price of one, the sum is not known.
        sum.add("claude-future-9", [1, 0, 0, 1]);
        assert_eq!(sum.dollars, None);
        sum.add("claude-opus-5-6", [1, 0, 0, 1]);
        assert_eq!(sum.dollars, None);
    }

    #[test]
    fn names_with_a_date_have_the_price_of_the_model() {
        assert_eq!(of("claude-opus-5-6-20261201"), of("claude-opus-5-6"));
        assert_eq!(of("claude-opus-5-6-preview"), None);
    }
}
