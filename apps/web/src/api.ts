const API = import.meta.env.VITE_API_URL ?? "http://localhost:3100";

export type Evidence = {
  token: string;
  symbol: string;
  name: string;
  price_usd: number;
  liquidity_usd: number;
  volume_24h_usd: number;
  price_change_24h_pct: number;
  top10_holder_pct: number;
  holders: number;
  mint_authority: string | null;
  freeze_authority: string | null;
  is_honeypot: boolean;
  gt_score: number;
  news: { title: string; url: string; source: string; posted_at: string }[];
  fetched_at: string;
};

export type Decision = {
  token: string;
  action: "BUY" | "WATCH" | "AVOID" | "EXIT";
  size_usd: number;
  confidence: number;
  reasons: string[];
  evidence_hash: string;
};

export type RunResult = {
  id: string;
  evidence: Evidence;
  decision: Decision;
  rationale: string;
};

export type StoredDecision = Decision & {
  id: string;
  user_id: string;
  evidence_json: string;
  rationale: string;
  created_at: string;
};

function auth(token: string): HeadersInit {
  return { authorization: `Bearer ${token}` };
}

async function json<T>(res: Response): Promise<T> {
  const body = await res.json();
  if (!res.ok) throw new Error(body.error ?? `HTTP ${res.status}`);
  return body as T;
}

export async function runDesk(address: string, token: string): Promise<RunResult> {
  const res = await fetch(`${API}/run`, {
    method: "POST",
    headers: { "content-type": "application/json", ...auth(token) },
    body: JSON.stringify({ address }),
  });
  return json<RunResult>(res);
}

export async function listDecisions(token: string): Promise<StoredDecision[]> {
  const res = await fetch(`${API}/decisions?limit=20`, { headers: auth(token) });
  const body = await json<{ decisions: StoredDecision[] }>(res);
  return body.decisions;
}

export async function getBrief(date: string, token: string): Promise<string> {
  const res = await fetch(`${API}/brief/${date}`, { headers: auth(token) });
  const body = await json<{ markdown: string }>(res);
  return body.markdown;
}

export const apiBase = API;
