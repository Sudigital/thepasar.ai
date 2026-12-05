import { useCallback, useEffect, useState } from "react";
import { usePrivy } from "@privy-io/react-auth";
import { isAddress } from "@solana/kit";
import {
  Activity,
  Database,
  LogIn,
  LogOut,
  RefreshCw,
  Search,
  ShieldCheck,
  TriangleAlert,
  UserRound,
  Wallet,
} from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import {
  Field,
  FieldDescription,
  FieldGroup,
  FieldLabel,
} from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import { Spinner } from "@/components/ui/spinner";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import {
  getBrief,
  listDecisions,
  runDesk,
  type Decision,
  type RunResult,
  type StoredDecision,
} from "./api";

const DEFAULT_TOKEN = "DezXAZ8z7PnrnRJjz3wXBoRgixCa6xjnB7YaB1pPB263";

function fmtUsd(n: number): string {
  if (n >= 1_000_000) return `$${(n / 1_000_000).toFixed(2)}m`;
  if (n >= 1_000) return `$${(n / 1_000).toFixed(1)}k`;
  return `$${n.toFixed(2)}`;
}

function actionVariant(action: Decision["action"]) {
  if (action === "BUY") return "default" as const;
  if (action === "WATCH") return "secondary" as const;
  return "destructive" as const;
}

function Stat({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex flex-col gap-1 rounded-lg border bg-muted/40 px-3 py-2">
      <span className="text-[11px] font-medium uppercase tracking-wider text-muted-foreground">
        {label}
      </span>
      <span className="text-sm font-semibold tabular-nums">{value}</span>
    </div>
  );
}

export default function App() {
  const { ready, authenticated, login, logout, getAccessToken, user } = usePrivy();
  const [address, setAddress] = useState(DEFAULT_TOKEN);
  const [result, setResult] = useState<RunResult | null>(null);
  const [decisions, setDecisions] = useState<StoredDecision[]>([]);
  const [brief, setBrief] = useState("");
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);
  const [booting, setBooting] = useState(true);
  const today = new Date().toISOString().slice(0, 10);
  const validAddress = isAddress(address.trim());

  const refresh = useCallback(async () => {
    try {
      const token = await getAccessToken();
      if (!token) return;
      const [nextDecisions, nextBrief] = await Promise.all([
        listDecisions(token),
        getBrief(today, token),
      ]);
      setDecisions(nextDecisions);
      setBrief(nextBrief);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not load the desk");
    } finally {
      setBooting(false);
    }
  }, [getAccessToken, today]);

  useEffect(() => {
    if (!ready) return;
    if (authenticated) {
      void refresh();
    } else {
      setBooting(false);
    }
  }, [ready, authenticated, refresh]);

  async function run() {
    setLoading(true);
    setError("");
    try {
      const token = await getAccessToken();
      if (!token) {
        login();
        return;
      }
      const next = await runDesk(address.trim(), token);
      setResult(next);
      await refresh();
    } catch (err) {
      setError(err instanceof Error ? err.message : "The desk run failed");
    } finally {
      setLoading(false);
    }
  }

  const header = (
    <header className="flex flex-col gap-5 md:flex-row md:items-end md:justify-between">
      <div className="flex flex-col gap-3">
        <Badge variant="outline" className="w-fit gap-1.5">
          <Activity data-icon="inline-start" />
          Thepasar · AI Agents
        </Badge>
        <h1 className="max-w-3xl text-4xl font-semibold tracking-tight text-balance md:text-5xl">
          Grounded trading agent for Solana&apos;s long tail.
        </h1>
        <p className="max-w-2xl text-sm leading-relaxed text-muted-foreground">
          Coingecko data in, a deterministic policy decides, the Anchor program
          records the hash. The model writes the rationale; it cannot invent a
          price.
        </p>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <Badge variant="secondary" className="gap-1.5">
          <Database data-icon="inline-start" />
          Data by Coingecko API
        </Badge>
        {authenticated ? (
          <>
            <Badge variant="outline" className="gap-1.5 font-mono">
              <UserRound data-icon="inline-start" />
              {user?.id ? `${user.id.slice(0, 12)}…` : "signed in"}
            </Badge>
            <Button variant="outline" size="sm" onClick={logout}>
              <LogOut data-icon="inline-start" />
              Sign out
            </Button>
          </>
        ) : (
          <Button size="sm" onClick={login} disabled={!ready}>
            <LogIn data-icon="inline-start" />
            Sign in
          </Button>
        )}
      </div>
    </header>
  );

  if (!authenticated) {
    return (
      <main className="mx-auto flex min-h-svh w-full max-w-6xl flex-col gap-6 px-6 py-12">
        {header}
        <Card>
          <CardHeader>
            <CardTitle>Sign in to run the desk</CardTitle>
            <CardDescription>
              Privy authenticates the wallet. The API verifies the access token
              and scopes every watchlist row and decision to your DID.
            </CardDescription>
          </CardHeader>
          <CardContent>
            <Button onClick={login} disabled={!ready}>
              <LogIn data-icon="inline-start" />
              {ready ? "Sign in with Privy" : "Loading…"}
            </Button>
          </CardContent>
        </Card>
      </main>
    );
  }

  return (
    <main className="mx-auto flex min-h-svh w-full max-w-6xl flex-col gap-6 px-6 py-12">
      {header}

      <Card>
        <CardHeader>
          <CardTitle className="flex items-center gap-2">
            <Search className="size-4 text-muted-foreground" />
            Run the desk
          </CardTitle>
          <CardDescription>
            Paste any Solana token address. The default is BONK.
          </CardDescription>
        </CardHeader>
        <CardContent className="flex flex-col gap-4">
          <FieldGroup>
            <Field>
              <FieldLabel htmlFor="token">Solana token address</FieldLabel>
              <div className="flex flex-col gap-2 sm:flex-row">
                <Input
                  id="token"
                  value={address}
                  onChange={(e) => setAddress(e.target.value)}
                  spellCheck={false}
                  className="font-mono text-xs"
                />
                <Button
                  onClick={run}
                  disabled={loading || !validAddress}
                  className="sm:w-36"
                >
                  {loading ? (
                    <Spinner data-icon="inline-start" />
                  ) : (
                    <ShieldCheck data-icon="inline-start" />
                  )}
                  {loading ? "Observing…" : "Run desk"}
                </Button>
              </div>
              <FieldDescription>
                Base58 Solana address, decoded with <code>@solana/kit</code>.
                The API re-validates before it calls Coingecko.
              </FieldDescription>
            </Field>
          </FieldGroup>
          {error && (
            <Alert variant="destructive">
              <TriangleAlert />
              <AlertTitle>Run failed</AlertTitle>
              <AlertDescription>{error}</AlertDescription>
            </Alert>
          )}
        </CardContent>
      </Card>

      {loading && !result && (
        <Card>
          <CardHeader>
            <Skeleton className="h-5 w-48" />
            <Skeleton className="h-4 w-72" />
          </CardHeader>
          <CardContent className="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
            {Array.from({ length: 8 }).map((_, i) => (
              <Skeleton key={i} className="h-16 w-full" />
            ))}
          </CardContent>
        </Card>
      )}

      {result && (
        <Card>
          <CardHeader className="gap-3">
            <div className="flex flex-wrap items-start justify-between gap-3">
              <div className="flex flex-col gap-1">
                <CardTitle className="text-2xl">
                  {result.evidence.name}{" "}
                  <span className="text-muted-foreground">
                    ({result.evidence.symbol})
                  </span>
                </CardTitle>
                <CardDescription className="font-mono text-xs">
                  {result.evidence.token}
                </CardDescription>
              </div>
              <div className="flex items-center gap-2">
                <Badge variant={actionVariant(result.decision.action)}>
                  {result.decision.action}
                </Badge>
                <Badge variant="outline">
                  {(result.decision.confidence * 100).toFixed(0)}% confidence
                </Badge>
                <Badge variant="secondary">
                  <Wallet data-icon="inline-start" />$
                  {result.decision.size_usd.toFixed(2)}
                </Badge>
              </div>
            </div>
          </CardHeader>
          <CardContent className="flex flex-col gap-5">
            <div className="grid gap-2 sm:grid-cols-2 lg:grid-cols-4">
              <Stat label="Price" value={`$${result.evidence.price_usd.toFixed(8)}`} />
              <Stat label="Liquidity" value={fmtUsd(result.evidence.liquidity_usd)} />
              <Stat label="24h volume" value={fmtUsd(result.evidence.volume_24h_usd)} />
              <Stat
                label="24h move"
                value={`${result.evidence.price_change_24h_pct.toFixed(1)}%`}
              />
              <Stat
                label="Top-10 holders"
                value={`${result.evidence.top10_holder_pct.toFixed(1)}%`}
              />
              <Stat label="Holders" value={result.evidence.holders.toLocaleString()} />
              <Stat
                label="Mint authority"
                value={result.evidence.mint_authority ? "live" : "revoked"}
              />
              <Stat
                label="Freeze authority"
                value={result.evidence.freeze_authority ? "live" : "revoked"}
              />
              <Stat
                label="Honeypot"
                value={result.evidence.is_honeypot ? "flagged" : "clear"}
              />
              <Stat label="GT score" value={result.evidence.gt_score.toFixed(0)} />
            </div>

            <Separator />

            <div className="grid gap-6 lg:grid-cols-[1.4fr_1fr]">
              <div className="flex flex-col gap-3">
                <h3 className="text-sm font-semibold">Why</h3>
                <ul className="flex flex-col gap-2 text-sm text-muted-foreground">
                  {result.decision.reasons.map((reason) => (
                    <li key={reason} className="flex gap-2">
                      <span className="mt-1 size-1.5 shrink-0 rounded-full bg-primary" />
                      {reason}
                    </li>
                  ))}
                </ul>
                <p className="text-sm leading-relaxed text-muted-foreground">
                  {result.rationale}
                </p>
              </div>
              <div className="flex flex-col gap-2 rounded-lg border bg-muted/30 p-4">
                <h3 className="text-sm font-semibold">Evidence hash</h3>
                <code className="break-all font-mono text-xs text-primary">
                  {result.decision.evidence_hash}
                </code>
                <p className="text-xs leading-relaxed text-muted-foreground">
                  Recomputed from the stored evidence; the on-chain{" "}
                  <code className="font-mono">DecisionRecord</code> holds the same
                  32 bytes.
                </p>
              </div>
            </div>
          </CardContent>
        </Card>
      )}

      <Card>
        <CardHeader>
          <div className="flex items-center justify-between gap-3">
            <div className="flex flex-col gap-1">
              <CardTitle>Decision log</CardTitle>
              <CardDescription>
                Every recorded decision, newest first.
              </CardDescription>
            </div>
            <Button variant="outline" size="sm" onClick={refresh} disabled={booting}>
              <RefreshCw data-icon="inline-start" />
              Refresh
            </Button>
          </div>
        </CardHeader>
        <CardContent>
          {booting ? (
            <div className="flex flex-col gap-2">
              <Skeleton className="h-10 w-full" />
              <Skeleton className="h-10 w-full" />
            </div>
          ) : decisions.length === 0 ? (
            <p className="py-8 text-center text-sm text-muted-foreground">
              No decisions yet. Run the desk on a token.
            </p>
          ) : (
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>Time</TableHead>
                  <TableHead>Token</TableHead>
                  <TableHead>Action</TableHead>
                  <TableHead className="text-right">Size</TableHead>
                  <TableHead>Evidence</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {decisions.map((d) => (
                  <TableRow key={d.id}>
                    <TableCell className="font-mono text-xs text-muted-foreground">
                      {d.created_at.slice(11, 19)}
                    </TableCell>
                    <TableCell className="font-mono text-xs">
                      {d.token.slice(0, 6)}…{d.token.slice(-4)}
                    </TableCell>
                    <TableCell>
                      <Badge variant={actionVariant(d.action)}>{d.action}</Badge>
                    </TableCell>
                    <TableCell className="text-right tabular-nums">
                      ${d.size_usd.toFixed(2)}
                    </TableCell>
                    <TableCell className="font-mono text-xs text-muted-foreground">
                      {d.evidence_hash.slice(0, 12)}…
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex flex-col gap-1">
              <CardTitle>Daily brief · {today}</CardTitle>
              <CardDescription>
                Shareable artifact with citations.
              </CardDescription>
            </div>
            <Badge variant="secondary">Data by Coingecko API</Badge>
          </div>
        </CardHeader>
        <CardContent>
          <pre className="max-h-105 overflow-auto rounded-lg border bg-muted/30 p-4 font-mono text-xs leading-relaxed whitespace-pre-wrap">
            {brief || "Run the desk to generate the brief."}
          </pre>
        </CardContent>
      </Card>
    </main>
  );
}
