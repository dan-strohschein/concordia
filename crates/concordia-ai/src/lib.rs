//! Runtime AI without an LLM (M4 4.12): a typed blackboard, event-driven behavior trees in a flat
//! array, and utility scoring. Deterministic: randomness only from the caller's seeded RNG.

mod act;
mod agent;
mod asking;
mod behavior_graph;
mod blackboard;
mod bt;
mod call;
mod chase;
mod choosing;
mod circle;
mod curves;
mod danger;
mod debug;
mod engine;
mod facing;
mod files;
mod group;
mod history;
mod interest;
mod key_rename;
mod llm;
mod loading;
mod module;
mod moves;
mod perception;
mod profile;
mod profile_check;
mod query;
mod scorer;
mod settings;
mod tick;
mod to_graph;
mod turns;
mod utility;

pub use act::{Acting, AiActAborted, AiActDone, AiActStarted, WaitingAct};
pub use agent::{Agent, AiTell, PREPARE, RunningTrees};
pub use asking::{Ask, Asking, BestPoint, QUERY, Queries, QueryCursor, QueryStats};
pub use behavior_graph::{compile_behavior, step_order};
pub use blackboard::{BbType, BbValue, Blackboard, BlackboardError};
pub use bt::{
    Abort, BehaviorTree, BtNode, CmpOp, NodeKind, Pace, ParallelPolicy, Spec, TaskKind, TreeError,
};
pub use call::{AiCalled, CALLS, Calls, Heard, HeardCall, KnownCall};
pub use chase::{Chase, HOME, Home, Rest, Searching};
pub use choosing::{Picked, Using, WantedAction};
pub use circle::{PLACES, Spot, Standing};
pub use curves::{
    AiCurveSample, AiCurveSampleParams, AiCurveSampleResult, CurveNode, MAX_CURVE_SAMPLES,
};
pub use danger::{Alarm, Alarms, DANGERS, Danger, DangerShape, IN_DANGER};
pub use debug::{
    MEMORY_LAYER, PLACES_LAYER, QUERIES_LAYER, SENSES_LAYER, TURNS_LAYER,
    geometry as debug_geometry,
};
pub use engine::{
    AiCast, AiConfig, AiCursor, AiDecision, AiRun, AiStats, Brain, THINK, Trees, add_ai_processors,
    insert_ai_resources,
};
pub use facing::{FACE, Moves};
pub use files::{
    AiFileEdit, AiFileEditParams, AiFileEditResult, AiProfileRead, AiProfileReadParams,
    AiProfileReadResult, AiQueryRead, AiQueryReadParams, AiQueryReadResult, BrainOffer, FileChange,
};
pub use group::{GROUP_PREFIX, GROUPS, Group, GroupRoles, Member, Role, RoleSlot, WhenLost};
pub use history::{
    AiHistory, AiHistoryParams, AiHistoryResult, Happened, History, HistoryEntry, KeyChange, Moment,
};
pub use interest::{Interest, Interests, Notice, Pick};
pub use key_rename::{AiKeyRename, AiKeyRenameParams, AiKeyRenameResult, KeyMention};
pub use llm::{
    DialogueRequest, LlmPoll, LlmProvider, LlmRequest, LlmService, LlmTicket, MockLlmProvider,
    MockReply, PlannerReply, PlannerRequest, action_schema, validate_reply,
};
pub use module::{
    AiInspect, AiInspectParams, AiInspectResult, AiModule, AiQueryRun, AiQueryRunParams,
    AiQueryRunResult, AiTrace, AiTraceParams, AiTraceResult, RunningNode, TracedTick,
};
pub use moves::{Moving, Route, RouteOrder, Step};
pub use perception::{
    AiDamaged, AiNoise, Faction, Memory, Perceiver, Remembered, SENSE, Sense, SenseCursor,
    add_perception,
};
pub use profile::{Given, PROFILE_FORMAT, PROFILES, Profile, Profiles, SettingNow, Variants};
pub use profile_check::{
    AiProfileCheck, AiProfileCheckParams, AiProfileCheckResult, ProfileProblem, check_profile,
};
pub use query::{
    Filter, Generator, JudgedPoint, Level, MAX_POINTS, Measure, Place, Places, PointScore,
    PositionQuery, Subject,
};
pub use scorer::Scorer;
pub use settings::{
    Action, ActionSettings, ActionTurn, Actions, CallsSettings, Following, GiveUpSettings,
    InterestSettings, Limit, LostSight, MovesSettings, PoolSettings, SensesSettings, Settings,
};
pub use tick::{
    BtState, Decision, NodeMem, PlaceNow, Status, TaskHost, Ticker, WantedPlace, WantedTurn,
};
pub use to_graph::behavior_to_graph;
pub use turns::{TURNS, Turn, TurnOrder, TurnPool, TurnPools, Turns};
pub use utility::{Choice, Consideration, Curve, Input, Selection, UtilityOption, choose, score};
