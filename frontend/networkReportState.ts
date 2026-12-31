import type { NetworkReport } from "./types";

/** Request identity for the network history report (mode + selected range). */
export function networkReportKey(
  range: { start: string; end: string },
  demo: boolean,
): string {
  return `${demo ? "demo" : "live"}|${range.start}|${range.end}`;
}

export type NetworkReportState = {
  key: string;
  report: NetworkReport | null;
  error: string;
  loading: boolean;
};

export function initialNetworkReportState(): NetworkReportState {
  return { key: "", report: null, error: "", loading: true };
}

/** Reset stale data immediately when range or demo mode changes. */
export function networkReportLoadStarted(
  previous: NetworkReportState,
  key: string,
): NetworkReportState {
  if (previous.key !== key) {
    return { key, report: null, error: "", loading: true };
  }
  if (previous.report) {
    return previous.error === "" ? previous : { ...previous, error: "" };
  }
  return { ...previous, error: "", loading: true };
}

export function networkReportResolved(
  previous: NetworkReportState,
  key: string,
  report: NetworkReport,
): NetworkReportState {
  if (previous.key !== key) return previous;
  return { key, report, error: "", loading: false };
}

/** A failed fetch never leaves an older/demo report looking like live data. */
export function networkReportRejected(
  previous: NetworkReportState,
  key: string,
  error: unknown,
): NetworkReportState {
  if (previous.key !== key) return previous;
  return { key, report: null, error: String(error), loading: false };
}

/** Hide any state that belongs to a previous key before effects run. */
export function networkReportSnapshotFor(
  state: NetworkReportState,
  key: string,
): { report: NetworkReport | null; error: string; loading: boolean } {
  if (state.key !== key) {
    return { report: null, error: "", loading: true };
  }
  return {
    report: state.report,
    error: state.error,
    loading: state.loading,
  };
}
