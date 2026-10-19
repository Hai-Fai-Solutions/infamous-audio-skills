# ui-kit follow-ups — baseline and re-probed Vizia facts

> Created by Task 0. Head hash at start: `c52a36d` on `design/rust-rewrite`
> (the review was written at `2aaba24`; the branch moved forward).

## Re-probed facts

| Fact | Verdict | One-sentence finding | Source |
|---|---|---|---|
| V1 | confirmed | On a second left `MouseDown` within `double_click_interval` at the same pixel, `event_manager.rs` increments `cx.clicks`, calls `meta.consume()`, and emits `MouseDoubleClick`; the outer `events` loop then skips the consumed event at lines 101–103 and 113–116. | `vizia_core-0.4.0/src/events/event_manager.rs:343–359` and `:113–116` |
| V2 | confirmed | `winit` emits `CursorMoved` with `PhysicalPosition<f64>`, `vizia_winit` forwards it as `WindowEvent::MouseMove(position.x as f32, position.y as f32)` unchanged, so `cx.mouse.cursor_x/y` are physical pixels and `cx.scale_factor()` is the factor used to reach logical units. | `vizia_winit-0.4.0/src/application.rs:671–675` |
| V3 | confirmed (run) | `Context::modify_timer` loops `while let Some(next) = running_timers.peek()` and only pops when `next.id == timer`; with two running timers, calling `modify_timer` on the non-head timer busy-loops forever. A headless `Context::default()` reproduces the hang when `t1` is started, time is allowed to pass, and `t2` is then started (`timeout 3 cargo run` exits 124). | `vizia_core-0.4.0/src/context/mod.rs:743–754` |
| V4 | confirmed | The key-down handler reloads styles unconditionally when `*code == Code::F5` with no debug-gate or feature-gate. | `vizia_core-0.4.0/src/events/event_manager.rs:553–555` |
| V5 | confirmed | `ScrollView::handle_event` on `MouseScroll` computes a logical delta and, when the view has overflow in that axis, emits `ScrollEvent` and calls `meta.consume()`, preventing ancestor scrollviews from seeing the wheel event. | `vizia_core-0.4.0/src/views/scrollview.rs:416–437` |

## Baseline counts

```text
cargo test -p infamous-ui-kit
    test result: ok. 123 passed; 0 failed; 0 ignored
    test result: ok. 6 passed; 0 failed; 0 ignored

cargo test -p infamous-ui-kit --no-default-features
    test result: ok. 96 passed; 0 failed; 0 ignored
    test result: ok. 6 passed; 0 failed; 0 ignored

cargo clippy -p infamous-ui-kit --all-targets -- -D warnings
    Finished `dev` profile (clean)

cargo xtask arch-check
    arch-check: ok
```
