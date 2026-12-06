import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { PrivyProvider } from "@privy-io/react-auth";
import { toSolanaWalletConnectors } from "@privy-io/react-auth/solana";
import App from "./App";
import "./index.css";

const appId = import.meta.env.VITE_PRIVY_APP_ID as string | undefined;

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    {appId ? (
      <PrivyProvider
        appId={appId}
        config={{
          appearance: { theme: "dark" },
          loginMethods: ["wallet", "email"],
          externalWallets: {
            solana: { connectors: toSolanaWalletConnectors() },
          },
        }}
      >
        <App />
      </PrivyProvider>
    ) : (
      <main className="mx-auto flex min-h-svh max-w-2xl flex-col justify-center gap-3 px-6">
        <h1 className="text-2xl font-semibold">Thepasar</h1>
        <p className="text-sm text-muted-foreground">
          Set <code className="font-mono text-primary">VITE_PRIVY_APP_ID</code>{" "}
          in <code className="font-mono">apps/web/.env</code> and restart the dev
          server. The API verifies the same Privy app id.
        </p>
      </main>
    )}
  </StrictMode>,
);
