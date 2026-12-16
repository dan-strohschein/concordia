//! Navigation and the date during a run (M21 21.37). Unreal's
//! `UNavigationSystemV1::ProjectPointToNavigation` and `FindPathToLocationSynchronously`; Godot's
//! `NavigationServer3D.map_get_closest_point` and `map_get_path`, and `NavigationAgent3D`'s path
//! queries. Answers come from the navmeshes built when play started, so they are the same on
//! every thread count and in a replay. The date is Unreal's `FDateTime::UtcNow` (Godot's
//! `Time.get_unix_time_from_system`): the session's logged start plus its real time.

use concordia_core::math::Vec3;
use concordia_script_protocol::Target;
use concordia_script_protocol::date::DateTime;
use concordia_script_protocol::nav::RebuildNavigation;
use concordia_script_protocol::query::NavRoute;

use super::RunCtx;

impl RunCtx<'_> {
    /// The nearest navmesh point within the navmesh's search box of `point`; `None` when nothing
    /// is that close.
    pub fn project_point_to_navigation(&self, point: Vec3) -> Result<Option<Vec3>, String> {
        self.world.nav_project(point, None)
    }

    /// The nearest navmesh point within `extent` (half sizes) of `point`.
    pub fn project_point_to_navigation_within(
        &self,
        point: Vec3,
        extent: Vec3,
    ) -> Result<Option<Vec3>, String> {
        self.world.nav_project(point, Some(extent))
    }

    /// A path from `from` to `to` on the navmesh under `from` (snapped to it); a `partial` path
    /// ends at the closest reachable point.
    pub fn find_path(&self, from: Vec3, to: Vec3) -> Result<NavRoute, String> {
        self.world.nav_path(from, to)
    }

    /// Rebuilds navigation (M21 21.46; Unreal's `UNavigationSystemV1::Build`, Godot's
    /// `NavigationRegion3D.bake_navigation_mesh`): `volume`'s navmesh when it is a
    /// `NavMeshVolume`, else every volume's (any entity is the world context). It starts next
    /// tick within the per-tick tile budget; queries use the last navmesh until it is done.
    /// Ground changed at run time is picked up without it.
    pub fn rebuild_navigation(&mut self, volume: impl Into<Target>) -> Result<(), String> {
        self.signal(volume, &RebuildNavigation::default())
    }

    /// The UTC date as the tick began; `None` before the session's first tick or on a backend
    /// without world queries (native).
    pub fn date_time(&self) -> Option<DateTime> {
        self.world.date_time()
    }

    /// The machine the session runs on (M21 21.58; Unreal's `FPlatformMisc::GetOSVersions`,
    /// `GetCPUBrand`, `GetPrimaryGPUBrand`); `None` before the first tick or without a host.
    pub fn machine_facts(&self) -> Option<concordia_script_protocol::report::MachineFacts> {
        self.world.machine()
    }
}
