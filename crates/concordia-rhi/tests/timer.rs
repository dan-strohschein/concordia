//! Timer scopes in command lists (M4 phase 4.1a): paired, not nested, unique, outside passes.

use concordia_rhi::{
    ClearValue, ColorAttachment, Command, CommandList, LoadOp, RenderPassDesc, StoreOp, TimerScope,
};

fn list(commands: Vec<Command>) -> CommandList {
    CommandList {
        label: "timers".into(),
        commands,
    }
}

fn begin_pass() -> Command {
    // Any handle will do: validation checks structure, not handles.
    Command::BeginRenderPass(RenderPassDesc {
        colors: vec![ColorAttachment {
            texture: concordia_rhi::Texture::from_raw(0, 0),
            resolve: None,
            load: LoadOp::Clear(ClearValue::Color([0.0; 4])),
            store: StoreOp::Store,
        }],
        depth: None,
        extent: None,
    })
}

/// The list is rejected, and the reason names `reason`.
fn rejected(commands: Vec<Command>, reason: &str) {
    let err = list(commands).validate().expect_err(reason);
    assert!(err.to_string().contains(reason), "{reason}: {err}");
}

#[test]
fn paired_scopes_validate() {
    let ok = list(vec![
        Command::BeginTimer(TimerScope(0)),
        begin_pass(),
        Command::EndRenderPass,
        Command::EndTimer,
        Command::BeginTimer(TimerScope(1)),
        Command::EndTimer,
    ]);
    ok.validate().expect("two sequential scopes");
}

#[test]
fn timer_scopes_must_pair_without_nesting() {
    rejected(vec![Command::BeginTimer(TimerScope(0))], "not ended");
    rejected(vec![Command::EndTimer], "without an open timer");
    rejected(
        vec![
            Command::BeginTimer(TimerScope(0)),
            Command::BeginTimer(TimerScope(1)),
            Command::EndTimer,
            Command::EndTimer,
        ],
        "no nesting",
    );
}

#[test]
fn timer_scope_ids_are_unique_per_list() {
    rejected(
        vec![
            Command::BeginTimer(TimerScope(4)),
            Command::EndTimer,
            Command::BeginTimer(TimerScope(4)),
            Command::EndTimer,
        ],
        "used twice",
    );
}

#[test]
fn timer_scopes_open_and_close_outside_render_passes() {
    rejected(
        vec![
            begin_pass(),
            Command::BeginTimer(TimerScope(0)),
            Command::EndRenderPass,
            Command::EndTimer,
        ],
        "outside render passes",
    );
    rejected(
        vec![
            Command::BeginTimer(TimerScope(0)),
            begin_pass(),
            Command::EndTimer,
            Command::EndRenderPass,
        ],
        "outside render passes",
    );
}

#[test]
fn draw_timers_sit_inside_a_render_pass_and_a_pass_timer() {
    list(vec![
        Command::BeginTimer(TimerScope(0)),
        begin_pass(),
        Command::BeginDrawTimer(TimerScope(1)),
        Command::EndDrawTimer,
        Command::BeginDrawTimer(TimerScope(2)),
        Command::EndDrawTimer,
        Command::EndRenderPass,
        Command::EndTimer,
    ])
    .validate()
    .expect("two draw spans inside a timed pass");
    list(vec![
        begin_pass(),
        Command::BeginDrawTimer(TimerScope(0)),
        Command::EndDrawTimer,
        Command::EndRenderPass,
    ])
    .validate()
    .expect("a draw span without a pass timer");
}

#[test]
fn draw_timers_open_and_close_inside_one_render_pass() {
    rejected(
        vec![
            Command::BeginDrawTimer(TimerScope(0)),
            Command::EndDrawTimer,
        ],
        "inside a render pass",
    );
    rejected(
        vec![
            begin_pass(),
            Command::BeginDrawTimer(TimerScope(0)),
            Command::EndRenderPass,
            Command::EndDrawTimer,
        ],
        "draw timer TimerScope(0) not ended before the render pass ends",
    );
}

#[test]
fn draw_timers_pair_without_nesting_and_share_scope_ids() {
    rejected(
        vec![
            begin_pass(),
            Command::BeginDrawTimer(TimerScope(0)),
            Command::BeginDrawTimer(TimerScope(1)),
            Command::EndDrawTimer,
            Command::EndDrawTimer,
            Command::EndRenderPass,
        ],
        "no nesting",
    );
    rejected(
        vec![begin_pass(), Command::EndDrawTimer, Command::EndRenderPass],
        "EndDrawTimer without an open draw timer",
    );
    rejected(
        vec![
            Command::BeginTimer(TimerScope(3)),
            begin_pass(),
            Command::BeginDrawTimer(TimerScope(3)),
            Command::EndDrawTimer,
            Command::EndRenderPass,
            Command::EndTimer,
        ],
        "used twice",
    );
}

#[test]
fn only_draw_boundary_devices_time_draws() {
    use concordia_rhi::TimestampGranularity as G;
    assert!(G::DrawBoundary.times_draws());
    for g in [G::None, G::CommandBuffer, G::StageBoundary] {
        assert!(!g.times_draws(), "{g:?}");
    }
}
