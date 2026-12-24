/** The confidential issue endpoint in infra/ingest/bug-report. */
const endpoint = "https://4otj4o7q3k6bd5vnk6mkf4gcde0mjbwq.lambda-url.eu-west-3.on.aws/";

type Report = {
  title: string;
  message: string;
  platform: string;
  app_version: string;
  os_version: string;
  log?: string;
};

export function reportBody(report: Report): string {
  let log = report.log;
  for (;;) {
    const body = JSON.stringify({ ...report, log: log || undefined });
    if (new TextEncoder().encode(body).length <= 64 * 1024) return body;
    if (!log) throw new Error("Please shorten the description and try again.");
    // Keep the most recent complete lines when JSON escaping takes extra space.
    const end = log.indexOf("\n", Math.floor(log.length / 4));
    log = end < 0 ? undefined : log.slice(end + 1);
  }
}

export async function sendReport(report: Report) {
  const body = reportBody(report);
  const controller = new AbortController();
  const timeout = setTimeout(() => controller.abort(), 30000);
  try {
    const response = await fetch(endpoint, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body,
      signal: controller.signal,
    });
    if (!response.ok) throw new Error();
  } catch {
    throw new Error("Couldn’t send the report. Check your connection and try again.");
  } finally {
    clearTimeout(timeout);
  }
}
