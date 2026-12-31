import type { AiStatus } from "@goodfiles/contracts";

const serverOf = (address: string | undefined): string | null =>
  address && URL.canParse(address) ? new URL(address).host || null : null;

interface Named {
  provider: string;
  baseUrl: string;
}

/**
 * The service that really receives the data: its server instead of the name of the provider when
 * the address of a known one was changed, or when there is no name.
 */
export function serviceName(
  { provider, baseUrl, providerName }: Named & { providerName?: string },
  providers: AiStatus["providers"],
): string {
  const known = providers.find(({ id }) => id === provider);
  const suggested = serverOf(known?.baseUrl);
  const server = serverOf(baseUrl);
  const name = providerName || known?.name;
  if (server && (!name || (suggested && suggested !== server))) return server;
  return name || baseUrl;
}
