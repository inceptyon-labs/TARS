import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { openUrl } from '@tauri-apps/plugin-opener';
import { Lock, RefreshCw } from 'lucide-react';
import { toast } from 'sonner';
import { isOpLocked, isOpMissing, opConnect, opStatus, type OpStatus } from '../lib/ipc';
import { cn } from '../lib/utils';
import { Button } from './ui/button';

const OP_INSTALL_URL = 'https://developer.1password.com/docs/cli/get-started/';

/** Passive 1Password status (never prompts). */
export function useOpStatus() {
  return useQuery({
    queryKey: ['op-status'],
    queryFn: opStatus,
    refetchInterval: 5000,
  });
}

/** Connect to 1Password (Touch ID when needed), then refetch everything. */
export function useOpConnect() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: opConnect,
    onSuccess: (status: OpStatus) => {
      queryClient.setQueryData(['op-status'], status);
      if (status.state === 'unlocked') {
        queryClient.invalidateQueries();
      } else if (status.state === 'missing') {
        toast.error('The 1Password CLI (op) is not installed');
      } else if (status.state === 'locked') {
        toast.error(`1Password is locked: ${status.message}`);
      }
    },
    onError: (err) => toast.error(`1Password: ${err}`),
  });
}

const chipStyle: Record<OpStatus['state'], { dot: string; label: string; hint: string }> = {
  unlocked: { dot: 'bg-green-500/80', label: '1Password', hint: '1Password connected' },
  locked: { dot: 'bg-amber-500/80', label: '1Password locked', hint: 'Click to unlock' },
  unknown: { dot: 'bg-muted-foreground/50', label: '1Password', hint: 'Click to connect' },
  missing: { dot: 'bg-red-500/80', label: 'op missing', hint: 'Install the 1Password CLI' },
};

/** Status chip for the sidebar footer. */
export function OnePasswordChip() {
  const { data } = useOpStatus();
  const connect = useOpConnect();
  const state = data?.state ?? 'unknown';
  const style = chipStyle[state];
  const title =
    data?.state === 'locked' && data.message ? `${style.hint}: ${data.message}` : style.hint;

  const onClick = () => {
    if (state === 'missing') {
      void openUrl(OP_INSTALL_URL);
    } else if (state !== 'unlocked') {
      connect.mutate();
    }
  };

  return (
    <button
      type="button"
      onClick={onClick}
      title={title}
      disabled={connect.isPending}
      className="flex items-center gap-1.5 rounded px-1 hover:bg-muted/30 transition-colors"
    >
      <div
        className={cn('w-1.5 h-1.5 rounded-full', style.dot, connect.isPending && 'animate-pulse')}
      />
      <span className="tars-version-text text-[10px]">{style.label}</span>
    </button>
  );
}

/**
 * Inline state for a surface that needs 1Password and got an error: locked
 * (with retry), op missing (with install link), or the error text.
 */
export function OnePasswordErrorState({
  error,
  onRetry,
  className,
}: {
  error: unknown;
  onRetry: () => void;
  className?: string;
}) {
  const connect = useOpConnect();
  const locked = isOpLocked(error);
  const missing = isOpMissing(error);

  const retry = async () => {
    if (locked) {
      const status = await connect.mutateAsync();
      if (status.state !== 'unlocked') return;
    }
    onRetry();
  };

  return (
    <div
      className={cn(
        'flex flex-col items-center justify-center gap-3 rounded-md border border-dashed p-6 text-center',
        className
      )}
    >
      <Lock className="h-5 w-5 text-muted-foreground" />
      <div className="space-y-1">
        <p className="text-sm font-medium">
          {missing
            ? 'The 1Password CLI is not installed'
            : locked
              ? '1Password is locked'
              : 'Could not reach 1Password'}
        </p>
        <p className="text-xs text-muted-foreground max-w-md">
          {missing
            ? 'TARS reads keys and secrets through op and the 1Password app.'
            : locked
              ? 'Unlock with Touch ID to see keys and secrets. Nothing falls back to a local copy.'
              : String(error)}
        </p>
      </div>
      {missing ? (
        <Button size="sm" variant="outline" onClick={() => void openUrl(OP_INSTALL_URL)}>
          Install op
        </Button>
      ) : (
        <Button
          size="sm"
          variant="outline"
          onClick={() => void retry()}
          disabled={connect.isPending}
        >
          <RefreshCw className={cn('h-3.5 w-3.5', connect.isPending && 'animate-spin')} />
          {locked ? 'Unlock' : 'Retry'}
        </Button>
      )}
    </div>
  );
}
