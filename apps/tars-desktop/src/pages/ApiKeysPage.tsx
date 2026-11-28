import { Key } from 'lucide-react';
import { useQuery } from '@tanstack/react-query';
import { useMemo, useState } from 'react';
import { listApiKeys, listProviders, type ApiKeySummary, type ProviderMetadata } from '../lib/ipc';
import { OnePasswordErrorState } from '../components/OnePasswordStatus';
import { ApiKeyProviderCard, OtherServiceCard } from '../components/ApiKeyProviderCard';
import { AddApiKeyDialog } from '../components/AddApiKeyDialog';

export function ApiKeysPage() {
  const [addingFor, setAddingFor] = useState<ProviderMetadata | null>(null);

  const providersQuery = useQuery({
    queryKey: ['providers'],
    queryFn: listProviders,
    staleTime: Infinity,
  });

  const keysQuery = useQuery({
    queryKey: ['api-keys'],
    queryFn: listApiKeys,
  });

  const keys = keysQuery.data;
  const keysByProvider = useMemo(() => {
    const map = new Map<string, ApiKeySummary[]>();
    for (const k of keys ?? []) {
      if (!k.provider_id) continue;
      const list = map.get(k.provider_id) ?? [];
      list.push(k);
      map.set(k.provider_id, list);
    }
    return map;
  }, [keys]);

  const otherGroups = useMemo(() => {
    const map = new Map<string, ApiKeySummary[]>();
    for (const k of keys ?? []) {
      if (k.provider_id) continue;
      const list = map.get(k.provider_name) ?? [];
      list.push(k);
      map.set(k.provider_name, list);
    }
    return [...map.entries()].sort(([a], [b]) => a.localeCompare(b));
  }, [keys]);

  return (
    <div className="h-full flex flex-col">
      <div className="shrink-0 border-b border-border bg-card/50 px-6 py-4">
        <h1 className="text-xl font-semibold flex items-center gap-2">
          <Key className="h-5 w-5" />
          API Keys
        </h1>
        <p className="text-sm text-muted-foreground mt-1">
          Provider API keys, stored in 1Password (vault Dev). Values are read on demand.
        </p>
      </div>
      <div className="flex-1 overflow-y-auto p-6">
        {keysQuery.isError ? (
          <OnePasswordErrorState error={keysQuery.error} onRetry={() => keysQuery.refetch()} />
        ) : providersQuery.isLoading ? (
          <p className="text-muted-foreground">Loading providers…</p>
        ) : providersQuery.isError ? (
          <p className="text-destructive">
            Failed to load providers: {String(providersQuery.error)}
          </p>
        ) : (
          <div className="space-y-8">
            <div className="grid gap-4 grid-cols-1 md:grid-cols-2 xl:grid-cols-3">
              {providersQuery.data?.map((p) => (
                <ApiKeyProviderCard
                  key={p.id}
                  provider={p}
                  keys={keysByProvider.get(p.id) ?? []}
                  onAddKey={setAddingFor}
                />
              ))}
            </div>
            {otherGroups.length > 0 && (
              <section className="space-y-3">
                <h2 className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
                  Other services
                </h2>
                <div className="grid gap-4 grid-cols-1 md:grid-cols-2 xl:grid-cols-3">
                  {otherGroups.map(([name, list]) => (
                    <OtherServiceCard key={name} name={name} keys={list} />
                  ))}
                </div>
              </section>
            )}
          </div>
        )}
      </div>

      <AddApiKeyDialog
        provider={addingFor}
        onOpenChange={(open) => {
          if (!open) setAddingFor(null);
        }}
      />
    </div>
  );
}
