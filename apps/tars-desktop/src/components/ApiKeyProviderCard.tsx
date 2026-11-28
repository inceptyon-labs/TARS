import {
  Plus,
  RefreshCw,
  Eye,
  EyeOff,
  Copy,
  Trash2,
  ShieldCheck,
  KeyRound,
  ChevronDown,
  ChevronRight,
} from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { toast } from 'sonner';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  apiKeyUsage,
  deleteApiKey,
  getPricingMetadata,
  listProviderModels,
  refreshModels,
  revealApiKey,
  rotateApiKey,
  validateApiKey,
  type ApiKeySummary,
  type ProviderMetadata,
} from '../lib/ipc';
import { ProviderLogo } from './ProviderLogo';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from './ui/dialog';

export interface ApiKeyProviderCardProps {
  provider: ProviderMetadata;
  keys: ApiKeySummary[];
  onAddKey: (provider: ProviderMetadata) => void;
}

const REVEAL_TIMEOUT_MS = 10_000;

function formatBalance(balance: unknown): string | null {
  if (balance == null) return null;
  if (typeof balance === 'number') return `$${balance.toFixed(2)}`;
  if (typeof balance === 'object') {
    const o = balance as Record<string, unknown>;
    const v = o.total_balance ?? o.balance ?? o.value;
    if (typeof v === 'string' && v.trim() !== '') return `$${v}`;
    if (typeof v === 'number') return `$${v.toFixed(2)}`;
  }
  return null;
}

function formatPrice(price: number | null): string {
  if (price == null) return '—';
  return `$${price.toFixed(2)}`;
}

function formatContextWindow(n: number | null): string {
  if (n == null) return '—';
  if (n >= 1000) return `${Math.round(n / 1000)}k`;
  return String(n);
}

function isPricingStale(iso: string | null): boolean {
  if (!iso) return false;
  const then = new Date(iso).getTime();
  if (Number.isNaN(then)) return false;
  return Date.now() - then > 14 * 24 * 60 * 60 * 1000;
}

function formatRelativeTime(iso: string | null): string | null {
  if (!iso) return null;
  const then = new Date(iso).getTime();
  if (Number.isNaN(then)) return null;
  const seconds = Math.floor((Date.now() - then) / 1000);
  if (seconds < 60) return 'just now';
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes}m ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours}h ago`;
  const days = Math.floor(hours / 24);
  return `${days}d ago`;
}

function RotateKeyDialog({
  k,
  onClose,
  onRotated,
}: {
  k: ApiKeySummary;
  onClose: () => void;
  /** Called after a successful replace, so the row drops any revealed old value. */
  onRotated: () => void;
}) {
  const [newKey, setNewKey] = useState('');
  const queryClient = useQueryClient();

  const usageQuery = useQuery({
    queryKey: ['api-key-usage', k.id],
    queryFn: () => apiKeyUsage(k.id),
    gcTime: 0,
  });
  const usage = usageQuery.data;

  const rotate = useMutation({
    mutationFn: () => rotateApiKey(k.id, newKey.trim()),
    onSuccess: (u) => {
      const n = u.templates.length;
      toast.success(
        `Replaced. ${n} template${n === 1 ? '' : 's'} resolve${n === 1 ? 's' : ''} to the new key on their next run.`
      );
      queryClient.invalidateQueries({ queryKey: ['api-keys'] });
      rotate.reset();
      onRotated();
      onClose();
    },
    onError: (err) => toast.error(`Failed to replace: ${String(err)}`),
  });

  // Only once the affected repos and services are on screen.
  const canSave = newKey.trim().length > 0 && usageQuery.isSuccess && !rotate.isPending;

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Replace key "{k.label}"</DialogTitle>
          <DialogDescription>
            The value in 1Password is edited in place. Everything below picks it up on its next run.
          </DialogDescription>
        </DialogHeader>

        <div className="space-y-2 text-sm" data-testid="rotate-usage">
          <p className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
            Affected
          </p>
          {usageQuery.isLoading ? (
            <p className="text-xs text-muted-foreground">Checking usage…</p>
          ) : usageQuery.isError ? (
            <p className="text-xs text-destructive">
              Could not load usage: {String(usageQuery.error)}
            </p>
          ) : usage &&
            usage.repos.length + usage.templates.length + usage.uranus_services.length === 0 ? (
            <p className="text-xs text-muted-foreground italic">Nothing references this key yet.</p>
          ) : usage ? (
            <div className="space-y-2 max-h-48 overflow-y-auto">
              {usage.repos.length > 0 && (
                <div>
                  <p className="text-xs text-muted-foreground">Repos</p>
                  <p className="text-xs">{usage.repos.join(', ')}</p>
                </div>
              )}
              {usage.templates.length > 0 && (
                <div>
                  <p className="text-xs text-muted-foreground">Templates</p>
                  <ul className="font-mono text-xs space-y-0.5">
                    {usage.templates.map((t) => (
                      <li key={`${t.repo}/${t.relative_path}/${t.variable}`}>
                        {t.repo}/{t.relative_path} {t.variable}
                      </li>
                    ))}
                  </ul>
                </div>
              )}
              {usage.uranus_services.length > 0 && (
                <div>
                  <p className="text-xs text-muted-foreground">Uranus services</p>
                  <p className="text-xs">{usage.uranus_services.join(', ')}</p>
                </div>
              )}
            </div>
          ) : null}
        </div>

        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (canSave) rotate.mutate();
          }}
          className="space-y-4"
        >
          <div className="space-y-1">
            <label htmlFor="rotate-key-value" className="text-sm font-medium">
              New key
            </label>
            <input
              id="rotate-key-value"
              type="password"
              value={newKey}
              onChange={(e) => setNewKey(e.target.value)}
              autoComplete="new-password"
              spellCheck={false}
              className="w-full px-3 py-2 text-sm font-mono rounded-md border border-border bg-background focus:outline-none focus:ring-2 focus:ring-ring"
            />
          </div>
          <DialogFooter>
            <button
              type="button"
              onClick={onClose}
              className="px-4 py-2 text-sm rounded-md border border-border hover:bg-muted/50 transition-colors"
            >
              Cancel
            </button>
            <button
              type="submit"
              disabled={!canSave}
              className="px-4 py-2 text-sm rounded-md bg-primary text-primary-foreground hover:bg-primary/90 disabled:opacity-50 disabled:cursor-not-allowed transition-colors"
            >
              {rotate.isPending ? 'Replacing…' : 'Replace key'}
            </button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

interface ApiKeyRowProps {
  k: ApiKeySummary;
  /** Validate is only offered for providers TARS can check. */
  canValidate: boolean;
}

function ApiKeyRow({ k, canValidate }: ApiKeyRowProps) {
  const [confirmingDelete, setConfirmingDelete] = useState(false);
  const [rotating, setRotating] = useState(false);
  const [revealedValue, setRevealedValue] = useState<string | null>(null);
  const hideTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const mountedRef = useRef(true);
  // Holds the latest reveal.reset so the unmount cleanup can call it without
  // capturing the first-render reveal object in a stale closure.
  const revealResetRef = useRef<(() => void) | null>(null);
  const queryClient = useQueryClient();

  const clearAutoHide = () => {
    if (hideTimerRef.current) {
      clearTimeout(hideTimerRef.current);
      hideTimerRef.current = null;
    }
  };

  const reveal = useMutation({
    mutationFn: () => revealApiKey(k.id),
    onSuccess: (value) => {
      if (!mountedRef.current) return;
      setRevealedValue(value);
      // Schedule auto-hide here (rather than via a separate helper that
      // captures `reveal` before its declaration) to keep the lifecycle of
      // plaintext exposure obvious in one place.
      clearAutoHide();
      hideTimerRef.current = setTimeout(() => {
        setRevealedValue(null);
        hideTimerRef.current = null;
        // Drop the plaintext from mutation cache too — keeping it would
        // defeat the auto-hide window.
        reveal.reset();
      }, REVEAL_TIMEOUT_MS);
    },
    onError: (err) => toast.error(`Failed to reveal: ${String(err)}`),
  });

  revealResetRef.current = reveal.reset;

  // Clear pending auto-hide, mark unmounted, and drop the plaintext from
  // mutation cache so any in-flight IPC mutation resolving after teardown
  // doesn't setState on a dead component or leave decrypted key material in
  // TanStack Query's mutation state until garbage collection.
  //
  // Reset mountedRef to true in the setup body (not just rely on the useRef
  // initial value) because React StrictMode's dev-time double-invoke runs
  // the cleanup once on a simulated unmount — without this restore, the
  // flag stays false for the real lifecycle and reveal.onSuccess's guard
  // silently drops the revealed plaintext.
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (hideTimerRef.current) {
        clearTimeout(hideTimerRef.current);
        hideTimerRef.current = null;
      }
      revealResetRef.current?.();
    };
  }, []);

  const remove = useMutation({
    mutationFn: () => deleteApiKey(k.id),
    onSuccess: () => {
      toast.success('Key moved to 1Password Archive');
      queryClient.invalidateQueries({ queryKey: ['api-keys'] });
    },
    onError: (err) => toast.error(`Failed to delete: ${String(err)}`),
  });

  const validate = useMutation({
    mutationFn: () => validateApiKey(k.id),
    onSuccess: (res) => {
      if (res.unverifiable) {
        toast(res.message ?? 'Key stored, but this provider cannot be auto-verified.');
      } else if (res.valid) {
        toast.success('Key is valid');
      } else {
        toast.error(res.message ? `Invalid: ${res.message}` : 'Key is invalid');
      }
      queryClient.invalidateQueries({ queryKey: ['api-keys'] });
    },
    onError: (err) => toast.error(`Validation failed: ${String(err)}`),
  });

  const handleToggleReveal = () => {
    if (revealedValue) {
      clearAutoHide();
      setRevealedValue(null);
      reveal.reset();
      return;
    }
    if (reveal.isPending) return;
    reveal.mutate();
  };

  // Copy routes through the same reveal mutation so it inherits:
  //   - the isPending guard (no parallel IPC decryptions),
  //   - the mountedRef guard inside onSuccess,
  //   - the auto-hide timer + reveal.reset() lifecycle for the plaintext.
  // The visible reveal-on-copy is intentional: the user sees what they're
  // about to paste.
  const handleCopy = async () => {
    try {
      const value = revealedValue ?? (await reveal.mutateAsync());
      if (!mountedRef.current) return;
      await navigator.clipboard.writeText(value);
      toast.success('Key copied to clipboard');
    } catch (err) {
      toast.error(`Failed to copy: ${String(err)}`);
    }
  };

  const validatedRel = formatRelativeTime(k.last_validated_at);

  return (
    <li className="rounded border border-border/60 bg-background/40 px-3 py-2">
      <div className="flex items-center justify-between gap-3">
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2">
            <span className="text-sm font-medium truncate">{k.label}</span>
            {k.last_valid === true && (
              <span className="text-[10px] uppercase tracking-wide px-1.5 py-0.5 rounded bg-emerald-500/15 text-emerald-600 dark:text-emerald-400 border border-emerald-500/30">
                Valid
              </span>
            )}
            {k.last_valid === false && (
              <span className="text-[10px] uppercase tracking-wide px-1.5 py-0.5 rounded bg-red-500/15 text-red-600 dark:text-red-400 border border-red-500/30">
                Invalid
              </span>
            )}
          </div>
          {k.repos.length > 0 && (
            <div className="flex flex-wrap gap-1 mt-0.5">
              {k.repos.map((r) => (
                <span
                  key={r}
                  className="text-[10px] px-1.5 py-0.5 rounded bg-muted/50 text-muted-foreground"
                >
                  {r}
                </span>
              ))}
            </div>
          )}
          <div className="text-xs text-muted-foreground font-mono select-none break-all">
            {revealedValue ?? '•'.repeat(20)}
          </div>
          {validatedRel && (
            <div className="text-[10px] text-muted-foreground mt-0.5">Validated {validatedRel}</div>
          )}
        </div>
        <div className="flex items-center gap-1 shrink-0">
          <button
            type="button"
            onClick={handleToggleReveal}
            disabled={reveal.isPending}
            aria-label={revealedValue ? 'Hide key' : 'Reveal key'}
            title={revealedValue ? 'Hide key' : 'Reveal key (auto-hides in 10s)'}
            className="p-1.5 rounded hover:bg-muted/50 transition-colors disabled:opacity-50 disabled:cursor-not-allowed"
          >
            {revealedValue ? <EyeOff className="h-3.5 w-3.5" /> : <Eye className="h-3.5 w-3.5" />}
          </button>
          <button
            type="button"
            onClick={handleCopy}
            disabled={reveal.isPending}
            aria-label="Copy key"
            title="Copy to clipboard"
            className="p-1.5 rounded hover:bg-muted/50 transition-colors disabled:opacity-50 disabled:cursor-not-allowed"
          >
            <Copy className="h-3.5 w-3.5" />
          </button>
          {canValidate && (
            <button
              type="button"
              onClick={() => validate.mutate()}
              disabled={validate.isPending}
              aria-label="Validate key"
              title="Re-validate against the provider"
              className="flex items-center gap-1 px-2 py-1 text-xs rounded border border-border hover:bg-muted/50 transition-colors disabled:opacity-50"
            >
              <ShieldCheck className="h-3 w-3" />
              Validate
            </button>
          )}
          <button
            type="button"
            onClick={() => setRotating(true)}
            aria-label="Replace key"
            title="Replace the key value in 1Password"
            className="p-1.5 rounded hover:bg-muted/50 transition-colors"
          >
            <KeyRound className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            onClick={() => setConfirmingDelete(true)}
            aria-label="Delete key"
            title="Move this key to 1Password's Archive"
            className="p-1.5 rounded text-destructive hover:bg-destructive/10 transition-colors"
          >
            <Trash2 className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>
      {confirmingDelete && (
        <div className="mt-2 flex items-center justify-between gap-3 rounded bg-destructive/10 px-3 py-2">
          <p className="text-xs">
            Move "{k.label}" to 1Password's Archive? Refused while templates or Uranus services
            still use it.
          </p>
          <div className="flex gap-1 shrink-0">
            <button
              type="button"
              onClick={() => setConfirmingDelete(false)}
              className="px-2 py-1 text-xs rounded border border-border hover:bg-muted/50"
            >
              Cancel
            </button>
            <button
              type="button"
              onClick={() => {
                setConfirmingDelete(false);
                remove.mutate();
              }}
              disabled={remove.isPending}
              className="px-2 py-1 text-xs rounded bg-destructive text-destructive-foreground hover:bg-destructive/90 disabled:opacity-50"
            >
              Move to Archive
            </button>
          </div>
        </div>
      )}
      {rotating && (
        <RotateKeyDialog
          k={k}
          onClose={() => setRotating(false)}
          onRotated={() => {
            clearAutoHide();
            setRevealedValue(null);
            reveal.reset();
          }}
        />
      )}
    </li>
  );
}

interface ModelIdCellProps {
  modelId: string;
  displayName: string | null;
}

function ModelIdCell({ modelId, displayName }: ModelIdCellProps) {
  const [copied, setCopied] = useState(false);
  const copyTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  // Reset the "copied" badge on unmount so a fast re-render doesn't leave a
  // dangling timer calling setState after teardown.
  useEffect(
    () => () => {
      if (copyTimerRef.current) clearTimeout(copyTimerRef.current);
    },
    []
  );

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(modelId);
      setCopied(true);
      if (copyTimerRef.current) clearTimeout(copyTimerRef.current);
      copyTimerRef.current = setTimeout(() => setCopied(false), 1500);
    } catch (err) {
      toast.error(`Copy failed: ${String(err)}`);
    }
  };

  const subtitle = displayName && displayName !== modelId ? displayName : null;

  return (
    <button
      type="button"
      onClick={handleCopy}
      aria-label={`Copy model id ${modelId}`}
      title={copied ? 'Copied!' : `Click to copy: ${modelId}`}
      className="group flex flex-col items-start text-left w-full hover:bg-muted/40 rounded px-1 -mx-1 py-0.5 transition-colors"
    >
      <span className="font-mono text-xs flex items-center gap-1.5">
        {modelId}
        {copied ? (
          <span className="text-[10px] font-sans font-medium text-emerald-600 dark:text-emerald-400">
            Copied
          </span>
        ) : (
          <Copy className="h-3 w-3 text-muted-foreground/50 opacity-0 group-hover:opacity-100 transition-opacity" />
        )}
      </span>
      {subtitle && (
        <span className="text-[10px] text-muted-foreground/80 font-normal">{subtitle}</span>
      )}
    </button>
  );
}

function ModelTable({ provider }: { provider: ProviderMetadata }) {
  const modelsQuery = useQuery({
    queryKey: ['provider-models', provider.id],
    queryFn: () => listProviderModels(provider.id),
    enabled: provider.supports_models,
  });

  const pricingQuery = useQuery({
    queryKey: ['pricing-metadata'],
    queryFn: getPricingMetadata,
    staleTime: 5 * 60 * 1000,
  });

  if (modelsQuery.isLoading) {
    return <p className="text-xs text-muted-foreground">Loading models…</p>;
  }
  if (modelsQuery.isError) {
    return <p className="text-xs text-destructive">Failed to load models.</p>;
  }
  const rows = modelsQuery.data ?? [];

  const meta = pricingQuery.data;
  const pricingRel = formatRelativeTime(meta?.last_refresh_at ?? null);
  const pricingStale = isPricingStale(meta?.last_refresh_at ?? null);
  const showWarning = !!meta?.last_error || pricingStale;

  return (
    <div className="space-y-1.5">
      {pricingRel && !showWarning && (
        <p className="text-[10px] text-muted-foreground">Prices updated {pricingRel}</p>
      )}
      {showWarning && (
        <p className="text-[10px] text-amber-600 dark:text-amber-400">
          {meta?.last_error ? '⚠ Last pricing fetch failed' : '⚠ Pricing data may be stale'}
        </p>
      )}
      {rows.length === 0 ? (
        <p className="text-xs text-muted-foreground italic">
          No models cached. Click Refresh Models to fetch the latest list.
        </p>
      ) : (
        <div className="overflow-x-auto rounded border border-border/60">
          <table className="w-full text-xs">
            <thead className="bg-muted/30">
              <tr>
                <th className="text-left px-2 py-1.5 font-medium">Model</th>
                <th className="text-right px-2 py-1.5 font-medium">Context</th>
                <th className="text-right px-2 py-1.5 font-medium">In $/1M</th>
                <th className="text-right px-2 py-1.5 font-medium">Out $/1M</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((m) => (
                <tr key={m.model_id} className="border-t border-border/40">
                  <td className="px-2 py-1.5">
                    <ModelIdCell modelId={m.model_id} displayName={m.display_name} />
                  </td>
                  <td className="px-2 py-1.5 text-right font-mono">
                    {formatContextWindow(m.context_window)}
                  </td>
                  <td className="px-2 py-1.5 text-right font-mono">{formatPrice(m.input_price)}</td>
                  <td className="px-2 py-1.5 text-right font-mono">
                    {formatPrice(m.output_price)}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}

const MODELS_EXPANDED_STORAGE_PREFIX = 'tars.apikey.models-expanded.';

function readModelsExpanded(providerId: string): boolean {
  try {
    const raw = localStorage.getItem(`${MODELS_EXPANDED_STORAGE_PREFIX}${providerId}`);
    if (raw == null) return true;
    return raw === '1';
  } catch {
    return true;
  }
}

function writeModelsExpanded(providerId: string, expanded: boolean): void {
  try {
    localStorage.setItem(`${MODELS_EXPANDED_STORAGE_PREFIX}${providerId}`, expanded ? '1' : '0');
  } catch {
    // Private-mode or quota errors are non-fatal — preference just won't persist.
  }
}

export function ApiKeyProviderCard({ provider, keys, onAddKey }: ApiKeyProviderCardProps) {
  const queryClient = useQueryClient();
  const balanceText = provider.supports_balance
    ? (keys.map((k) => formatBalance(k.balance)).find((b) => b != null) ?? null)
    : null;

  const [modelsExpanded, setModelsExpanded] = useState<boolean>(() =>
    readModelsExpanded(provider.id)
  );
  const toggleModelsExpanded = () => {
    setModelsExpanded((prev) => {
      const next = !prev;
      writeModelsExpanded(provider.id, next);
      return next;
    });
  };

  // Share the query cache with ModelTable via identical key — used here only
  // to show the model count in the collapsed header without a second fetch.
  const modelsQuery = useQuery({
    queryKey: ['provider-models', provider.id],
    queryFn: () => listProviderModels(provider.id),
    enabled: provider.supports_models,
  });
  const modelCount = modelsQuery.data?.length ?? 0;

  const refresh = useMutation({
    mutationFn: () => refreshModels(provider.id),
    onSuccess: (count) => {
      toast.success(`Refreshed ${count} model${count === 1 ? '' : 's'}`);
      queryClient.invalidateQueries({ queryKey: ['provider-models', provider.id] });
      // Pricing is re-applied server-side inside refresh_models; invalidate so
      // the metadata stamp ("Prices updated Xm ago") updates without a manual
      // page refresh.
      queryClient.invalidateQueries({ queryKey: ['pricing-metadata'] });
    },
    onError: (err) => toast.error(`Refresh failed: ${String(err)}`),
  });

  return (
    <div className="rounded-lg border border-border bg-card p-4 flex flex-col gap-4">
      <div className="flex items-start justify-between gap-2">
        <div className="flex items-start gap-3 min-w-0">
          <ProviderLogo
            providerId={provider.id}
            providerName={provider.display_name}
            className="h-8 w-8 shrink-0 mt-0.5 object-contain"
          />
          <div className="min-w-0">
            <h2 className="font-semibold truncate">{provider.display_name}</h2>
            <p className="text-xs text-muted-foreground truncate" title={provider.key_format_hint}>
              Format: {provider.key_format_hint}
            </p>
          </div>
        </div>
        {provider.supports_balance && (
          <span
            data-testid="balance-badge"
            className="shrink-0 text-xs font-mono px-2 py-0.5 rounded-full bg-emerald-500/15 text-emerald-600 dark:text-emerald-400 border border-emerald-500/30"
            title="Account balance"
          >
            {balanceText ?? '—'}
          </span>
        )}
      </div>

      {keys.length === 0 ? (
        <p className="text-sm text-muted-foreground italic">
          No keys stored. Click Add Key to get started.
        </p>
      ) : (
        <ul className="space-y-2">
          {keys.map((k) => (
            <ApiKeyRow key={k.id} k={k} canValidate />
          ))}
        </ul>
      )}

      {provider.supports_models && (
        <div className="space-y-2">
          <button
            type="button"
            onClick={toggleModelsExpanded}
            aria-expanded={modelsExpanded}
            aria-controls={`models-panel-${provider.id}`}
            className="flex items-center gap-1.5 w-full text-xs font-semibold uppercase tracking-wide text-muted-foreground hover:text-foreground transition-colors"
          >
            {modelsExpanded ? (
              <ChevronDown className="h-3.5 w-3.5" />
            ) : (
              <ChevronRight className="h-3.5 w-3.5" />
            )}
            <span>Models</span>
            {modelCount > 0 && (
              <span className="ml-1 text-[10px] font-normal normal-case tracking-normal text-muted-foreground/80">
                ({modelCount})
              </span>
            )}
          </button>
          {modelsExpanded && (
            <div id={`models-panel-${provider.id}`}>
              <ModelTable provider={provider} />
            </div>
          )}
        </div>
      )}

      <div className="flex items-center gap-2">
        <button
          type="button"
          onClick={() => onAddKey(provider)}
          className="flex items-center gap-1.5 px-3 py-1.5 text-sm rounded-md border border-border hover:bg-muted/50 transition-colors"
        >
          <Plus className="h-3.5 w-3.5" />
          Add Key
        </button>
        {provider.supports_models && (
          <button
            type="button"
            onClick={() => refresh.mutate()}
            disabled={refresh.isPending || keys.length === 0}
            title={
              keys.length === 0
                ? 'Add a key first to enable model refresh'
                : 'Re-fetch the model list from the provider'
            }
            className="flex items-center gap-1.5 px-3 py-1.5 text-sm rounded-md border border-border hover:bg-muted/50 transition-colors disabled:opacity-50 disabled:cursor-not-allowed"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${refresh.isPending ? 'animate-spin' : ''}`} />
            Refresh Models
          </button>
        )}
      </div>
    </div>
  );
}

/** Keys for services TARS cannot validate: reveal / copy / replace / delete only. */
export function OtherServiceCard({ name, keys }: { name: string; keys: ApiKeySummary[] }) {
  return (
    <div className="rounded-lg border border-border bg-card p-4 flex flex-col gap-4">
      <div className="flex items-center gap-3 min-w-0">
        <ProviderLogo
          providerId={keys[0]?.provider_slug ?? ''}
          providerName={name}
          className="h-8 w-8 shrink-0 rounded object-contain"
        />
        <h2 className="font-semibold truncate">{name}</h2>
      </div>
      <ul className="space-y-2">
        {keys.map((k) => (
          <ApiKeyRow key={k.id} k={k} canValidate={false} />
        ))}
      </ul>
    </div>
  );
}
