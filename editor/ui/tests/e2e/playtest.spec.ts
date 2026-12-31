// Play with client windows (M22 22.3d): the editor's Play starts a server here and two real client
// windows, one is played, and the other shows it. Needs a display, as the windows are real.
import { type Engine, expect, test } from "./engine";

test.use({ project: { example: "m22-coop", scene: "scenes/arena.scene.ron" } });

type Fighter = { components: { NetOwner: { player: number }; Transform: { translation: [number, number, number] } } };

const inClient = async <T>(engine: Engine, client: number, method: string, params: object): Promise<T> =>
  (await engine.agent.call<{ result: T }>("net.playtest.call", { client, method, params })).result;

/** Where `player` stands along x on `client`'s screen. */
async function seenAt(engine: Engine, client: number, player: number): Promise<number> {
  const ask = { with: ["coop.Fighter"], world: "play" };
  const { rows } = await inClient<{ rows: Fighter[] }>(engine, client, "query.run", ask);
  return rows.find((r) => r.components.NetOwner.player === player)?.components.Transform.translation[0] ?? NaN;
}

test("play_opens_two_clients_and_one_sees_the_other_walk", async ({ page, engine }) => {
  test.setTimeout(180_000);
  await page.setViewportSize({ width: 1600, height: 1000 });
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  await page.getByLabel("Play with").selectOption("2 client windows");
  await page.getByRole("button", { name: "Play", exact: true }).click();
  const rows = page.getByRole("row", { name: /^Client \d/ });
  await expect(rows).toHaveCount(2, { timeout: 30_000 });
  await expect(page.getByText("In the game")).toHaveCount(2, { timeout: 90_000 });

  const status = await engine.agent.call<{ clients: { player: number }[] }>("net.playtest.status");
  const one = status.clients[0]?.player ?? NaN;
  const before = await seenAt(engine, 2, one);
  const press = (pressed: boolean) =>
    inClient(engine, 1, "input.inject", { events: [{ event: { Key: { key: "D", pressed } } }] });
  await press(true);
  await expect.poll(() => seenAt(engine, 2, one), { timeout: 30_000 }).toBeGreaterThan(before + 1);
  await press(false);

  const lag = page.getByLabel("Client 2: lag one way, in milliseconds");
  await lag.fill("150");
  await lag.press("Enter");
  const simulated = async () => {
    const stats = await inClient<{ connection: { simulated: { latency_ms: number } } }>(engine, 2, "net.stats", {});
    return stats.connection.simulated.latency_ms;
  };
  await expect.poll(simulated).toBe(150);
  await expect(rows.first().getByText(/kB\/s/)).toBeVisible();

  await page.getByRole("button", { name: "Stop", exact: true }).click();
  await expect(rows).toHaveCount(0);
  await expect(page.getByLabel("Play with")).toBeEnabled();
});
