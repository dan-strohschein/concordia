// What an export made (M19 19.9): the archive, sizes by kind, and what needs attention.
import { formatBytes, type PackageReport } from "./package";

/** A titled list, or nothing when it is empty. */
function Notes({ title, items }: { title: string; items: readonly string[] }) {
  if (items.length === 0) return null;
  return (
    <section aria-label={title}>
      <h3 className="cn-settings-heading">{title}</h3>
      <ul className="cn-export-notes">
        {items.map((item) => (
          <li key={item}>{item}</li>
        ))}
      </ul>
    </section>
  );
}

/** Sizes by kind, the player last. */
function Sizes({ report }: { report: PackageReport }) {
  return (
    <table className="cn-export-sizes" aria-label="Sizes by kind">
      <thead>
        <tr>
          <th scope="col">Kind</th>
          <th scope="col">Items</th>
          <th scope="col">On disk</th>
        </tr>
      </thead>
      <tbody>
        {report.sizes.map((s) => (
          <tr key={s.kind}>
            <th scope="row">{s.kind}</th>
            <td>{s.entries}</td>
            <td>{formatBytes(s.packed_bytes)}</td>
          </tr>
        ))}
        <tr>
          <th scope="row">player</th>
          <td>1</td>
          <td>{formatBytes(report.player_bytes)}</td>
        </tr>
      </tbody>
    </table>
  );
}

/** The report of a build into `out`. */
export function ExportReport({ out, report }: { out: string; report: PackageReport }) {
  return (
    <div className="cn-export-report">
      <h2 className="cn-settings-heading">{report.ok ? "Exported" : "The export failed"}</h2>
      <p className="cn-export-status" role="status" data-state={report.ok ? "ready" : "error"}>
        {report.ok
          ? `${report.game} ${report.version} is in ${out}/${report.archive ?? ""} (${formatBytes(report.archive_bytes)}).`
          : (report.error ?? "Unknown error")}
      </p>
      {report.dev && report.ok && (
        <p className="cn-settings-note">A dev build: it answers the Engine API on this computer. Not for players.</p>
      )}
      {report.ok && <Sizes report={report} />}
      <Notes title="Missing shader variants" items={report.missing_variants.map((m) => `${m.variant}: ${m.reason}`)} />
      <Notes title="Warnings" items={report.warnings} />
      <Notes title="Native code (exporting it needs Rust; playing it doesn't)" items={report.native_code} />
    </div>
  );
}
