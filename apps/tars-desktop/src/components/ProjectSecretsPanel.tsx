import { useState } from 'react';
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import {
  ChevronRight,
  ChevronDown,
  KeyRound,
  Eye,
  EyeOff,
  Plus,
  Trash2,
  Shield,
  Copy,
  Check,
  Pencil,
  X,
} from 'lucide-react';
import { toast } from 'sonner';
import {
  listProjectSecrets,
  getProjectSecret,
  saveProjectSecret,
  updateProjectSecret,
  deleteProjectSecret,
  migrateSecretsTo1Password,
} from '../lib/ipc';
import type { NoteField, SecretResponse, SecretInput, SecretSummary } from '../lib/types';
import { OnePasswordErrorState } from './OnePasswordStatus';
import { Button } from './ui/button';
import { Input } from './ui/input';
import { Label } from './ui/label';
import { Textarea } from './ui/textarea';

interface ProjectSecretsPanelProps {
  projectId: string;
}

const emptyInput: SecretInput = { name: '', key: '', url: '', notes: '' };

function SecretForm({
  initial,
  onSave,
  onCancel,
  saving,
}: {
  initial: SecretInput;
  onSave: (input: SecretInput) => void;
  onCancel: () => void;
  saving: boolean;
}) {
  const [form, setForm] = useState<SecretInput>(initial);

  const handleSave = () => {
    if (!form.name.trim()) {
      toast.error('Name is required');
      return;
    }
    if (!form.key.trim()) {
      toast.error('Key / secret value is required');
      return;
    }
    onSave({
      ...form,
      name: form.name.trim(),
      key: form.key.trim(),
      url: form.url.trim(),
      notes: form.notes.trim(),
    });
  };

  return (
    <div className="border border-border rounded-md p-3 space-y-3 bg-muted/20">
      <div className="grid grid-cols-2 gap-3">
        <div className="space-y-1">
          <Label className="text-xs text-muted-foreground">Name</Label>
          <Input
            className="h-8 text-sm"
            value={form.name}
            onChange={(e) => setForm({ ...form, name: e.target.value })}
            placeholder="e.g. OpenAI API Key"
            autoFocus
          />
        </div>
        <div className="space-y-1">
          <Label className="text-xs text-muted-foreground">Key / Secret</Label>
          <Input
            className="h-8 text-sm font-mono"
            type="password"
            value={form.key}
            onChange={(e) => setForm({ ...form, key: e.target.value })}
            placeholder="sk-..."
          />
        </div>
      </div>
      <div className="space-y-1">
        <Label className="text-xs text-muted-foreground">URL</Label>
        <Input
          className="h-8 text-sm"
          value={form.url}
          onChange={(e) => setForm({ ...form, url: e.target.value })}
          placeholder="https://api.example.com (optional)"
        />
      </div>
      <div className="space-y-1">
        <Label className="text-xs text-muted-foreground">Notes</Label>
        <Textarea
          className="text-sm min-h-[60px] resize-none"
          value={form.notes}
          onChange={(e) => setForm({ ...form, notes: e.target.value })}
          placeholder="Additional details (optional)"
          rows={2}
        />
      </div>
      <div className="flex gap-2 justify-end">
        <Button size="sm" variant="ghost" onClick={onCancel} className="h-7 text-xs">
          Cancel
        </Button>
        <Button
          size="sm"
          onClick={handleSave}
          disabled={saving}
          className="h-7 text-xs"
          onKeyDown={(e) => e.key === 'Enter' && handleSave()}
        >
          Save
        </Button>
      </div>
    </div>
  );
}

function SecretRow({
  projectId,
  secret,
  onDeleted,
  onUpdated,
}: {
  projectId: string;
  secret: SecretSummary;
  onDeleted: () => void;
  onUpdated: () => void;
}) {
  const [expanded, setExpanded] = useState(false);
  const [revealed, setRevealed] = useState<SecretResponse | null>(null);
  const [editing, setEditing] = useState(false);
  const [copiedField, setCopiedField] = useState<string | null>(null);

  const revealMutation = useMutation({
    mutationFn: () => getProjectSecret(projectId, secret.id),
    onSuccess: (data) => setRevealed(data),
    onError: (err) => toast.error(`Failed to reveal: ${err}`),
  });

  const updateMutation = useMutation({
    mutationFn: (input: SecretInput) => updateProjectSecret(projectId, secret.id, input),
    onSuccess: () => {
      setEditing(false);
      setRevealed(null);
      onUpdated();
      toast.success('Secret updated');
    },
    onError: (err) => toast.error(`Failed to update: ${err}`),
  });

  const deleteMutation = useMutation({
    mutationFn: () => deleteProjectSecret(projectId, secret.id),
    onSuccess: () => {
      onDeleted();
      toast.success('Secret deleted');
    },
    onError: (err) => toast.error(`Failed to delete: ${err}`),
  });

  const handleExpand = () => {
    if (!expanded && !revealed) {
      revealMutation.mutate();
    }
    setExpanded(!expanded);
  };

  const toggleRevealKey = () => {
    if (revealed) {
      setRevealed(null);
    } else {
      revealMutation.mutate();
    }
  };

  const copyToClipboard = async (value: string, field: string) => {
    await navigator.clipboard.writeText(value);
    setCopiedField(field);
    setTimeout(() => setCopiedField(null), 2000);
  };

  const handleEdit = async () => {
    if (!revealed) {
      try {
        const data = await getProjectSecret(projectId, secret.id);
        setRevealed(data);
        setEditing(true);
      } catch {
        toast.error('Failed to load secret for editing');
      }
    } else {
      setEditing(true);
    }
  };

  if (editing && revealed) {
    return (
      <SecretForm
        initial={{
          name: revealed.name,
          key: revealed.key,
          url: revealed.url,
          notes: revealed.notes,
        }}
        onSave={(input) => updateMutation.mutate(input)}
        onCancel={() => setEditing(false)}
        saving={updateMutation.isPending}
      />
    );
  }

  return (
    <div className="border border-border rounded-md bg-muted/10 overflow-hidden">
      <div className="flex items-center gap-3 px-3 py-2">
        <button
          onClick={handleExpand}
          className="flex items-center gap-2 min-w-0 flex-1 text-left hover:text-primary transition-colors"
        >
          {expanded ? (
            <ChevronDown className="h-3.5 w-3.5 text-muted-foreground flex-shrink-0" />
          ) : (
            <ChevronRight className="h-3.5 w-3.5 text-muted-foreground flex-shrink-0" />
          )}
          <span className="text-sm font-medium truncate">{secret.name}</span>
        </button>
        <button
          type="button"
          onClick={() => copyToClipboard(secret.reference, 'reference')}
          className="hidden sm:flex items-center gap-1 min-w-0 max-w-[40%] text-[11px] font-mono text-muted-foreground/60 hover:text-foreground"
          title="Copy 1Password reference"
        >
          <span className="truncate">{secret.reference}</span>
          {copiedField === 'reference' ? (
            <Check className="h-3 w-3 flex-shrink-0 text-emerald-400" />
          ) : (
            <Copy className="h-3 w-3 flex-shrink-0" />
          )}
        </button>
        <div className="flex items-center gap-1 flex-shrink-0">
          <Button
            size="sm"
            variant="ghost"
            onClick={handleEdit}
            className="h-7 w-7 p-0"
            title="Edit"
          >
            <Pencil className="h-3.5 w-3.5" />
          </Button>
          <Button
            size="sm"
            variant="ghost"
            onClick={() => deleteMutation.mutate()}
            className="h-7 w-7 p-0 text-muted-foreground hover:text-destructive"
            title="Delete"
          >
            <Trash2 className="h-3.5 w-3.5" />
          </Button>
        </div>
      </div>

      {expanded && (
        <div className="px-3 pb-3 pt-1 space-y-2 border-t border-border/50">
          {/* Key / Secret */}
          <div className="flex items-center gap-2">
            <span className="text-xs text-muted-foreground w-12 flex-shrink-0">Key</span>
            <div className="flex-1 min-w-0">
              {revealed ? (
                <span className="text-sm font-mono text-muted-foreground truncate block">
                  {revealed.key}
                </span>
              ) : (
                <span className="text-sm text-muted-foreground/40 tracking-widest">••••••••</span>
              )}
            </div>
            <Button
              size="sm"
              variant="ghost"
              onClick={toggleRevealKey}
              className="h-6 w-6 p-0"
              title={revealed ? 'Hide' : 'Reveal'}
            >
              {revealed ? <EyeOff className="h-3 w-3" /> : <Eye className="h-3 w-3" />}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              onClick={async () => {
                if (revealed) {
                  copyToClipboard(revealed.key, 'key');
                } else {
                  try {
                    const data = await getProjectSecret(projectId, secret.id);
                    copyToClipboard(data.key, 'key');
                  } catch {
                    toast.error('Failed to copy');
                  }
                }
              }}
              className="h-6 w-6 p-0"
              title="Copy key"
            >
              {copiedField === 'key' ? (
                <Check className="h-3 w-3 text-emerald-400" />
              ) : (
                <Copy className="h-3 w-3" />
              )}
            </Button>
          </div>

          {/* URL */}
          {(revealed?.url || !revealed) && (
            <div className="flex items-center gap-2">
              <span className="text-xs text-muted-foreground w-12 flex-shrink-0">URL</span>
              <div className="flex-1 min-w-0">
                {revealed ? (
                  revealed.url ? (
                    <span className="text-sm font-mono text-muted-foreground truncate block">
                      {revealed.url}
                    </span>
                  ) : (
                    <span className="text-xs text-muted-foreground/30 italic">none</span>
                  )
                ) : (
                  <span className="text-sm text-muted-foreground/40 tracking-widest">••••••••</span>
                )}
              </div>
              {revealed?.url && (
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() => copyToClipboard(revealed.url, 'url')}
                  className="h-6 w-6 p-0"
                  title="Copy URL"
                >
                  {copiedField === 'url' ? (
                    <Check className="h-3 w-3 text-emerald-400" />
                  ) : (
                    <Copy className="h-3 w-3" />
                  )}
                </Button>
              )}
            </div>
          )}

          {/* Notes */}
          {(revealed?.notes || !revealed) && (
            <div className="flex items-start gap-2">
              <span className="text-xs text-muted-foreground w-12 flex-shrink-0 pt-0.5">Notes</span>
              <div className="flex-1 min-w-0">
                {revealed ? (
                  revealed.notes ? (
                    <span className="text-sm text-muted-foreground whitespace-pre-wrap">
                      {revealed.notes}
                    </span>
                  ) : (
                    <span className="text-xs text-muted-foreground/30 italic">none</span>
                  )
                ) : (
                  <span className="text-sm text-muted-foreground/40 tracking-widest">••••••••</span>
                )}
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

/** A value imported from an env file: reveal and copy only. */
function EnvFieldRow({ projectId, field }: { projectId: string; field: NoteField }) {
  const [value, setValue] = useState<string | null>(null);
  const [copied, setCopied] = useState<'value' | 'reference' | null>(null);

  const read = async () => (await getProjectSecret(projectId, field.id)).key;

  const copy = async (text: string, what: 'value' | 'reference') => {
    await navigator.clipboard.writeText(text);
    setCopied(what);
    setTimeout(() => setCopied(null), 2000);
  };

  const toggle = async () => {
    if (value !== null) {
      setValue(null);
      return;
    }
    try {
      setValue(await read());
    } catch (err) {
      toast.error(`Failed to reveal: ${err}`);
    }
  };

  return (
    <div className="flex items-center gap-2 px-3 py-1.5">
      <span className="w-48 flex-shrink-0 truncate font-mono text-xs" title={field.name}>
        {field.name}
      </span>
      <span className="min-w-0 flex-1 truncate font-mono text-xs text-muted-foreground">
        {value ?? <span className="tracking-widest text-muted-foreground/40">••••••••</span>}
      </span>
      <button
        type="button"
        onClick={() => void copy(field.reference, 'reference')}
        className="hidden md:flex items-center gap-1 max-w-[35%] text-[11px] font-mono text-muted-foreground/60 hover:text-foreground"
        title="Copy 1Password reference"
      >
        <span className="truncate">{field.reference}</span>
        {copied === 'reference' ? (
          <Check className="h-3 w-3 flex-shrink-0 text-emerald-400" />
        ) : (
          <Copy className="h-3 w-3 flex-shrink-0" />
        )}
      </button>
      <Button
        size="sm"
        variant="ghost"
        onClick={() => void toggle()}
        className="h-6 w-6 p-0"
        title={value !== null ? 'Hide' : 'Reveal'}
      >
        {value !== null ? <EyeOff className="h-3 w-3" /> : <Eye className="h-3 w-3" />}
      </Button>
      <Button
        size="sm"
        variant="ghost"
        onClick={async () => {
          try {
            await copy(value ?? (await read()), 'value');
          } catch (err) {
            toast.error(`Failed to copy: ${err}`);
          }
        }}
        className="h-6 w-6 p-0"
        title="Copy value"
      >
        {copied === 'value' ? (
          <Check className="h-3 w-3 text-emerald-400" />
        ) : (
          <Copy className="h-3 w-3" />
        )}
      </Button>
    </div>
  );
}

export function ProjectSecretsPanel({ projectId }: ProjectSecretsPanelProps) {
  const queryClient = useQueryClient();
  const [isExpanded, setIsExpanded] = useState(false);
  const [isAdding, setIsAdding] = useState(false);

  const { data, error, refetch } = useQuery({
    queryKey: ['project-secrets', projectId],
    queryFn: () => listProjectSecrets(projectId),
    enabled: !!projectId && isExpanded,
  });
  const secrets = data?.secrets ?? [];
  const envSections = data?.env_sections ?? [];
  const envFieldCount = envSections.reduce((n, sec) => n + sec.fields.length, 0);
  const legacyCount = data?.legacy_count ?? 0;

  const migrate = useMutation({
    mutationFn: migrateSecretsTo1Password,
    onSuccess: (report) => {
      const moved =
        report.api_keys.cleared +
        report.project_secrets.cleared +
        report.developer_credentials.cleared;
      if (report.errors.length > 0) {
        toast.error(`Moved ${moved}; ${report.errors.length} failed: ${report.errors.join('; ')}`);
      } else {
        toast.success(`Moved ${moved} secrets to 1Password`);
      }
      void queryClient.invalidateQueries();
    },
    onError: (err) => toast.error(`Move to 1Password failed: ${err}`),
  });

  const saveMutation = useMutation({
    mutationFn: (input: SecretInput) => saveProjectSecret(projectId, input),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ['project-secrets', projectId] });
      setIsAdding(false);
      toast.success('Secret saved to 1Password');
    },
    onError: (err) => toast.error(`Failed to save: ${err}`),
  });

  const invalidate = () => {
    queryClient.invalidateQueries({ queryKey: ['project-secrets', projectId] });
  };

  return (
    <div className="tars-panel rounded-lg overflow-hidden">
      <div className="flex items-center justify-between px-4 py-3 bg-muted/30 border-b border-border">
        <button
          onClick={() => setIsExpanded(!isExpanded)}
          className="flex items-center gap-3 hover:text-primary transition-colors"
        >
          {isExpanded ? (
            <ChevronDown className="h-4 w-4 text-muted-foreground" />
          ) : (
            <ChevronRight className="h-4 w-4 text-muted-foreground" />
          )}
          <KeyRound className="h-4 w-4 text-amber-400" />
          <span className="font-medium">Secrets</span>
          {secrets.length + envFieldCount > 0 && (
            <span className="text-xs text-muted-foreground bg-muted px-2 py-0.5 rounded-full">
              {secrets.length + envFieldCount}
            </span>
          )}
          <span className="flex items-center gap-1 text-xs text-emerald-400/70">
            <Shield className="h-3 w-3" />
            1Password
          </span>
        </button>
        {isExpanded && (
          <Button
            size="sm"
            variant="ghost"
            onClick={() => setIsAdding(!isAdding)}
            className="h-7 gap-1.5 text-xs"
          >
            {isAdding ? <X className="h-3 w-3" /> : <Plus className="h-3 w-3" />}
            {isAdding ? 'Cancel' : 'Add'}
          </Button>
        )}
      </div>

      {isExpanded && (
        <div className="p-4 space-y-3">
          <p className="text-xs text-muted-foreground">
            {data?.item_id
              ? `Stored in 1Password · ${data.item_title ?? 'Secure Note'}`
              : 'Created in 1Password on first save'}
          </p>

          {legacyCount > 0 && (
            <div className="flex items-center gap-3 rounded-md border border-amber-500/40 bg-amber-500/5 px-3 py-2">
              <p className="flex-1 text-xs text-amber-500">
                {legacyCount} of this project's secrets {legacyCount === 1 ? 'is' : 'are'} still in
                TARS's old store and not shown here. Moving runs for every secret TARS still holds,
                checks each one in 1Password, then clears the old copy.
              </p>
              <Button
                size="sm"
                variant="outline"
                className="h-7 text-xs"
                onClick={() => migrate.mutate()}
                disabled={migrate.isPending}
              >
                {migrate.isPending ? 'Moving...' : 'Move to 1Password'}
              </Button>
            </div>
          )}

          {error != null && <OnePasswordErrorState error={error} onRetry={() => refetch()} />}

          {isAdding && (
            <SecretForm
              initial={emptyInput}
              onSave={(input) => saveMutation.mutate(input)}
              onCancel={() => setIsAdding(false)}
              saving={saveMutation.isPending}
            />
          )}

          {error == null &&
            secrets.length === 0 &&
            envFieldCount === 0 &&
            legacyCount === 0 &&
            !isAdding && (
              <p className="text-xs text-muted-foreground/60 italic py-2">
                No secrets stored. Store API keys, passwords, and credentials in this project's
                1Password note.
              </p>
            )}

          {secrets.map((secret) => (
            <SecretRow
              key={secret.id}
              projectId={projectId}
              secret={secret}
              onDeleted={invalidate}
              onUpdated={invalidate}
            />
          ))}

          {envSections.length > 0 && (
            <div className="space-y-2 pt-1">
              <p className="text-xs font-medium text-muted-foreground">
                From env files <span className="font-normal">· edit them in Environment</span>
              </p>
              {envSections.map((section) => (
                <div
                  key={section.id}
                  className="overflow-hidden rounded-md border border-border bg-muted/10"
                >
                  <div className="border-b border-border/50 px-3 py-1.5 font-mono text-[11px] text-muted-foreground">
                    {section.label}
                  </div>
                  <div className="divide-y divide-border/40">
                    {section.fields.map((field) => (
                      <EnvFieldRow key={field.id} projectId={projectId} field={field} />
                    ))}
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
