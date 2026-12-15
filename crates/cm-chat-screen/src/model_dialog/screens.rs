//! The `/model` dialog as Claude Code drew it, recorded in a throwaway session: the dialog alone,
//! from the line above it down to its footer.

/// The first with a footer in lower case, in 100 columns.
pub(super) const V2_1_341: &str = "▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔
  Select model
  Your pick is the default for new sessions. For other models, use --model.

  ❯ 1. Default (recommended) ✔  Use the default model (currently Opus 5.5) · $4/$20 per Mtok
    2. Opus                     Opus 5.5 · Best for everyday, complex tasks · $4/$20 per Mtok
    3. Fable                    Fable 5.2 · Most capable for your hardest and longest-running
                                tasks · $8/$40 per Mtok
    4. Sonnet                   Sonnet 5.5 · Efficient for routine tasks · $2/$10 per Mtok
    5. Haiku                    Haiku 5.5 · Fastest for quick answers · $0.10/$0.50 per Mtok
                                ($0.50/$2.50 for prompts over 100k)

  ◐ Medium effort (default) ←/→ to adjust

  ↑/↓ to navigate · s to use this session only · enter to save · esc to cancel";

/// In 100 columns.
pub(super) const V2_1_346: &str = "▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔
  Select model
  Your pick is the default for new sessions. For other models, use --model.

  ❯ 1. Default (recommended) ✔  Use the default model (currently Opus 5.5) · $4/$20 per Mtok
    2. Opus                     Opus 5.5 · For complex work and everyday tasks · $4/$20 per Mtok
    3. Fable                    Fable 5.2 · For your toughest challenges · $8/$40 per Mtok
    4. Sonnet                   Sonnet 5.5 · Most efficient for simpler tasks · $2/$10 per Mtok
    5. Haiku                    Haiku 5.5 · Fastest for quick answers · $0.10/$0.50 per Mtok
                                ($0.50/$2.50 for prompts over 100k)

  ◐ Medium effort (default) ←/→ to adjust

  ↑/↓ to navigate · s to use this session only · enter to save · esc to cancel";

/// In 60 columns: no hint of the arrow keys, no word of what a model is for, and a footer
/// wrapped inside its end.
pub(super) const V2_1_346_NARROW: &str =
    "▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔
  Select model
  Your pick is the default for new sessions. For other
  models, use --model.

  ❯ 1. Default (recommended) ✔  Use the default model
                                (currently Opus 5.5)
    2. Opus                     Opus 5.5
    3. Fable                    Fable 5.2
    4. Sonnet                   Sonnet 5.5
    5. Haiku                    Haiku 5.5

  $4/$20 per Mtok

  ◐ Medium effort (default) ←/→ to adjust

  s to use this session only · enter to save · esc to
  cancel";
