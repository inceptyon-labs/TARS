import { useEffect, useRef, useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { listen } from '@tauri-apps/api/event';
import { Rocket, Save, Server } from 'lucide-react';
import { toast } from 'sonner';
import { OnePasswordErrorState } from '../components/OnePasswordStatus';
import { Button } from '../components/ui/button';
import {
  deployUranusEnv,
  listUranusServices,
  revealUranusEnv,
  saveUranusEnv,
  uranusEnvVariables,
  uranusReferences,
  type DeployLine,
  type UranusService,
} from '../lib/ipc';
import { cn } from '../lib/utils';

function shortDate(iso: string | null): string {
  if (!iso) return '';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  const days = Math.floor((Date.now() - d.getTime()) / 86_400_000);
  if (days < 1) return 'today';
  if (days < 31) return `${days}d ago`;
  return d.toLocaleDateString();
}

function EnvEditor({ service }: { service: UranusService }) {
  const queryClient = useQueryClient();
  const [content, setContent] = useState<string | null>(null);
  const [dirty, setDirty] = useState(false);
  const [log, setLog] = useState<DeployLine[]>([]);
  const [deploying, setDeploying] = useState(false);
  const logRef = useRef<HTMLDivElement>(null);

  // Values stay in memory only while this editor is mounted.
  // Drop the plaintext from state on teardown.
  useEffect(() => () => setContent(null), []);

  useEffect(() => {
    logRef.current?.scrollTo({ top: logRef.current.scrollHeight });
  }, [log]);

  // Names only, shown on selection; values stay hidden until Edit .env.
  const variables = useQuery({
    queryKey: ['uranus-env-variables', service.name],
    queryFn: () => uranusEnvVariables(service.name),
  });

  const load = useMutation({
    mutationFn: () => revealUranusEnv(service.name),
    onSuccess: (text) => {
      setContent(text);
      setDirty(false);
    },
    onError: (err) => toast.error(`Failed to load .env: ${err}`),
  });

  const save = useMutation({
    mutationFn: () => saveUranusEnv(service.name, content ?? ''),
    onSuccess: () => {
      setDirty(false);
      toast.success(`Saved ${service.name} .env`);
      void queryClient.invalidateQueries({ queryKey: ['uranus-env-variables', service.name] });
      void queryClient.invalidateQueries({ queryKey: ['uranus-services'] });
      void queryClient.invalidateQueries({ queryKey: ['uranus-references'] });
    },
    onError: (err) => toast.error(`Failed to save: ${err}`),
  });

  const deploy = async () => {
    setLog([]);
    setDeploying(true);
    const unlisten = await listen<DeployLine>('uranus-deploy', (event) => {
      if (event.payload.name === service.name) setLog((prev) => [...prev, event.payload]);
    });
    try {
      const result = await deployUranusEnv(service.name);
      if (result.success) toast.success(`Deployed ${service.name}`);
      else toast.error(`Deploy failed (exit ${result.exit_code ?? 'unknown'})`);
    } catch (err) {
      toast.error(`Deploy failed: ${err}`);
    } finally {
      unlisten();
      setDeploying(false);
    }
  };

  return (
    <div className="space-y-3">
      <div className="flex items-center gap-2">
        <div className="min-w-0 flex-1">
          <h2 className="text-lg font-semibold">{service.name}</h2>
          <p className="truncate text-xs text-muted-foreground">
            {service.title}
            {service.updated_at && ` · updated ${shortDate(service.updated_at)}`}
          </p>
        </div>
        {content === null ? (
          <Button
            size="sm"
            variant="outline"
            onClick={() => load.mutate()}
            disabled={load.isPending}
          >
            Edit .env
          </Button>
        ) : (
          <Button size="sm" onClick={() => save.mutate()} disabled={!dirty || save.isPending}>
            <Save className="h-3.5 w-3.5" />
            Save
          </Button>
        )}
        <Button
          size="sm"
          variant="outline"
          onClick={() => void deploy()}
          disabled={deploying || dirty}
          title={dirty ? 'Save first' : undefined}
        >
          <Rocket className="h-3.5 w-3.5" />
          {deploying ? 'Deploying...' : 'Deploy env'}
        </Button>
      </div>

      {content === null &&
        (variables.isLoading ? (
          <p className="text-sm text-muted-foreground">Reading .env...</p>
        ) : variables.error ? (
          <OnePasswordErrorState error={variables.error} onRetry={() => void variables.refetch()} />
        ) : variables.data && variables.data.length > 0 ? (
          <div className="overflow-hidden rounded-md border border-border">
            <table className="w-full text-sm">
              <tbody>
                {variables.data.map((v) => (
                  <tr
                    key={`${v.line}-${v.variable}`}
                    className="border-b border-border last:border-0"
                  >
                    <td className="px-3 py-1.5 font-mono text-xs">{v.variable}</td>
                    <td className="px-3 py-1.5 text-xs text-muted-foreground">
                      {v.kind === 'reference' ? (
                        <span className="rounded bg-amber-500/10 px-1.5 py-0.5 text-amber-500">
                          {v.item_title ?? 'missing 1Password item'}
                        </span>
                      ) : v.kind === 'empty' ? (
                        'empty'
                      ) : (
                        '••••••••'
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ) : (
          <p className="text-sm text-muted-foreground">This .env has no variables.</p>
        ))}

      {content !== null && (
        <>
          <textarea
            value={content}
            readOnly={save.isPending}
            onChange={(e) => {
              setContent(e.target.value);
              setDirty(true);
            }}
            spellCheck={false}
            autoComplete="off"
            className="h-80 w-full rounded-md border border-input bg-background p-3 font-mono text-xs"
          />
          <p className="text-xs text-muted-foreground">
            Provider keys appear as {'{{ op://Dev/<id>/credential }}'}; leave them as they are, they
            resolve at deploy.
          </p>
        </>
      )}

      {log.length > 0 && (
        <div
          ref={logRef}
          className="max-h-64 overflow-auto rounded-md border border-border bg-muted/30 p-2 font-mono text-xs"
        >
          {log.map((l, i) => (
            <div key={i} className={cn(l.stream === 'stderr' && 'text-amber-500')}>
              {l.line}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

export function UranusPage() {
  const [selected, setSelected] = useState<string | null>(null);

  const {
    data: services = [],
    error,
    refetch,
    isLoading,
  } = useQuery({ queryKey: ['uranus-services'], queryFn: listUranusServices });

  // Can take several seconds the first time; services render without it.
  const { data: refs, error: refsError } = useQuery({
    queryKey: ['uranus-references'],
    queryFn: uranusReferences,
    enabled: services.length > 0,
    staleTime: 60_000,
  });

  const service = services.find((s) => s.name === selected);

  return (
    <div className="flex h-full flex-col">
      <div className="flex items-center gap-2 border-b border-border px-6 py-4">
        <Server className="h-5 w-5" />
        <h1 className="text-xl font-semibold">Uranus</h1>
      </div>
      <div className="flex-1 overflow-y-auto p-6">
        {error ? (
          <OnePasswordErrorState error={error} onRetry={() => void refetch()} />
        ) : isLoading ? (
          <p className="text-sm text-muted-foreground">Loading services...</p>
        ) : services.length === 0 ? (
          <p className="text-sm text-muted-foreground">No Uranus services found.</p>
        ) : (
          <div className="grid grid-cols-1 gap-6 lg:grid-cols-[320px_1fr]">
            {refsError != null && (
              <p className="text-xs text-destructive lg:col-span-2">
                Could not read which 1Password items the services reference: {String(refsError)}
              </p>
            )}
            <div className="space-y-2">
              {services.map((s) => {
                const items = refs?.[s.name];
                return (
                  <button
                    key={s.name}
                    type="button"
                    onClick={() => setSelected(s.name)}
                    className={cn(
                      'w-full rounded-lg border border-border bg-card p-3 text-left hover:bg-muted/50',
                      selected === s.name && 'border-primary'
                    )}
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="font-medium">{s.name}</span>
                      <span className="text-[11px] text-muted-foreground">
                        {shortDate(s.updated_at)}
                      </span>
                    </div>
                    <div className="truncate text-xs text-muted-foreground">{s.title}</div>
                    {items && items.length > 0 && (
                      <div className="mt-2 flex flex-wrap gap-1">
                        {items.map((it) => (
                          <span
                            key={it.id}
                            className="rounded bg-amber-500/10 px-1.5 py-0.5 text-[10px] text-amber-500"
                          >
                            {it.title ?? 'unknown item'}
                          </span>
                        ))}
                      </div>
                    )}
                  </button>
                );
              })}
            </div>
            <div>
              {service ? (
                <EnvEditor key={service.name} service={service} />
              ) : (
                <p className="text-sm text-muted-foreground">Select a service.</p>
              )}
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
