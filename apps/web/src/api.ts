const API = import.meta.env.VITE_API_URL ?? "http://localhost:3100";
const CLUSTER = import.meta.env.VITE_SOLANA_CLUSTER ?? "devnet";

/** A live authority keeps its address; "unknown" is not a revocation. */
export type Authority = "revoked" | "unknown" | { live: string };

export type Evidence = {
  token: string;
  symbol: string;
  name: string;
  price_usd: number;
  liquidity_usd: number;
  volume_24h_usd: number;
  price_change_24h_pct: number;
  top10_holder_pct: number | null;
  holders: number | null;
  mint_authority: Authority;
  freeze_authority: Authority;
  is_honeypot: boolean | null;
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
  /** The exact canonical bytes the hash was taken over. */
  evidence_json: string;
  decision: Decision;
  rationale: string;
  tx_signature: string;
  explorer_url: string;
};

export type StoredDecision = Decision & {
  id: string;
  user_id: string;
  evidence_json: string;
  rationale: string;
  tx_signature: string | null;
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

export async function listWatch(token: string): Promise<string[]> {
  const res = await fetch(`${API}/watchlist`, { headers: auth(token) });
  const body = await json<{ watchlist: string[] }>(res);
  return body.watchlist;
}

export async function addWatch(address: string, token: string): Promise<string[]> {
  const res = await fetch(`${API}/watchlist`, {
    method: "POST",
    headers: { "content-type": "application/json", ...auth(token) },
    body: JSON.stringify({ address }),
  });
  const body = await json<{ watchlist: string[] }>(res);
  return body.watchlist;
}

export async function removeWatch(address: string, token: string): Promise<string[]> {
  const res = await fetch(`${API}/watchlist/${address}`, {
    method: "DELETE",
    headers: auth(token),
  });
  const body = await json<{ watchlist: string[] }>(res);
  return body.watchlist;
}

export function explorerUrl(signature: string): string {
  return `https://explorer.solana.com/tx/${signature}?cluster=${CLUSTER}`;
}

/** SHA-256 of the stored canonical document, hex encoded. */
export async function sha256Hex(text: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
  return Array.from(new Uint8Array(digest))
    .map((byte) => byte.toString(16).padStart(2, "0"))
    .join("");
}

export const apiBase = API;
