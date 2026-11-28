import { useEffect, useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  Link2,
  Pencil,
  Plus,
  Terminal,
  Trash2,
  X,
} from 'lucide-react';
import { toast } from 'sonner';
import {
  applyProjectEnvChange,
  getProjectEnv,
  listRepointTargets,
  previewProjectEnvChange,
  rollback,
  type EnvChange,
  type EnvPreview,
  type EnvRow,
  type EnvRowKind,
  type EnvTemplate,
} from '../lib/ipc';
import { cn } from '../lib/utils';
import { OnePasswordErrorState } from './OnePasswordStatus';
import { Button } from './ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from './ui/dialog';
import { Input } from './ui/input';
import { Label } from './ui/label';

const kindLabel: Record<EnvRowKind, { label: string; className: string }> = {
  provider_key: { label: 'provider key', className: 'bg-amber-500/10 text-amber-500' },
  project_value: { label: 'project value', className: 'bg-blue-500/10 text-blue-400' },
  other_item: { label: 'other item', className: 'bg-purple-500/10 text-purple-400' },
  empty_literal: { label: 'empty', className: 'bg-muted text-muted-foreground' },
  literal: { label: 'literal', className: 'bg-muted text-muted-foreground' },
};

type FlowMode = 'edit' | 'repoint' | 'add' | 'remove';

interface Flow {
  mode: FlowMode;
  template: EnvTemplate;
  row?: EnvRow;
  change?: EnvChange;
  preview?: EnvPreview;
}

function DiffBlock({ diff }: { diff: string }) {
  if (!diff.trim()) {
    return <p className="text-xs text-muted-foreground">The template file does not change.</p>;
  }
  return (
    <pre className="max-h-56 overflow-auto rounded-md border border-border bg-muted/30 p-2 text-xs font-mono">
      {diff.split('\n').map((line, i) => (
        <div
          key={i}
          className={cn(
            line.startsWith('+') && 'bg-green-500/10 text-green-500',
            line.startsWith('-') && 'bg-red-500/10 text-red-500'
          )}
        >
          {line || ' '}
        </div>
      ))}
    </pre>
  );
}

function CopyText({ text }: { text: string }) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      toast.error('Failed to copy');
    }
  };
  return (
    <button
      type="button"
      onClick={() => void copy()}
      title="Copy command"
      className="flex items-center gap-1.5 min-w-0 text-[11px] font-mono text-muted-foreground hover:text-foreground"
    >
      <Terminal className="h-3 w-3 flex-shrink-0" />
      <span className="truncate">{text}</span>
      {copied ? (
        <Check className="h-3 w-3 text-green-500 flex-shrink-0" />
      ) : (
        <Copy className="h-3 w-3 flex-shrink-0" />
      )}
    </button>
  );
}

function RepointPicker({
  onChange,
}: {
  onChange: (target: { itemId: string; field: string } | null) => void;
}) {
  const [search, setSearch] = useState('');
  const [selected, setSelected] = useState<string | null>(null);
  const [field, setField] = useState('credential');
  const {
    data: targets = [],
    error,
    refetch,
    isLoading,
  } = useQuery({ queryKey: ['env-repoint-targets'], queryFn: listRepointTargets });

  if (error) return <OnePasswordErrorState error={error} onRetry={() => void refetch()} />;

  const q = search.trim().toLowerCase();
  const shown = targets.filter((t) => !q || t.title.toLowerCase().includes(q)).slice(0, 50);
  const update = (id: string | null, f: string) => {
    onChange(id && f.trim() ? { itemId: id, field: f.trim() } : null);
  };

  return (
    <div className="space-y-3">
      <div className="space-y-1.5">
        <Label>1Password item</Label>
        <Input
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          placeholder="Search items"
        />
        <div className="max-h-44 overflow-y-auto rounded-md border border-border">
          {isLoading ? (
            <p className="p-2 text-xs text-muted-foreground">Loading items...</p>
          ) : shown.length === 0 ? (
            <p className="p-2 text-xs text-muted-foreground">No matching items</p>
          ) : (
            shown.map((t) => (
              <button
                key={t.id}
                type="button"
                onClick={() => {
                  setSelected(t.id);
                  update(t.id, field);
                }}
                className={cn(
                  'flex w-full items-center justify-between gap-2 px-2 py-1.5 text-left text-sm hover:bg-muted/50',
                  selected === t.id && 'bg-primary/10'
                )}
              >
                <span className="truncate">{t.title}</span>
                <span className="text-[10px] text-muted-foreground">{t.category}</span>
              </button>
            ))
          )}
        </div>
      </div>
      <div className="space-y-1.5">
        <Label htmlFor="env-field">Field</Label>
        <Input
          id="env-field"
          value={field}
          onChange={(e) => {
            setField(e.target.value);
            update(selected, e.target.value);
          }}
          className="font-mono"
          placeholder="credential or section/field"
        />
      </div>
    </div>
  );
}

function ChangeDialog({
  flow,
  projectId,
  projectPath,
  onClose,
  onApplied,
}: {
  flow: Flow;
  projectId: string;
  projectPath: string;
  onClose: () => void;
  onApplied: () => void;
}) {
  const { mode, template, row } = flow;
  const [stage, setStage] = useState<'form' | 'preview'>(mode === 'remove' ? 'preview' : 'form');
  const [change, setChange] = useState<EnvChange | null>(null);
  const [preview, setPreview] = useState<EnvPreview | null>(null);
  const [name, setName] = useState('');
  const [value, setValue] = useState('');
  const [target, setTarget] = useState<{ itemId: string; field: string } | null>(null);
  const [error, setError] = useState<unknown>(null);

  const previewMutation = useMutation({
    mutationFn: (c: EnvChange) => previewProjectEnvChange(projectId, c),
    onSuccess: (p, c) => {
      setChange(c);
      setPreview(p);
      setStage('preview');
      setError(null);
    },
    onError: (err) => setError(err),
  });

  const applyMutation = useMutation({
    mutationFn: (c: EnvChange) => applyProjectEnvChange(projectId, c),
    onSuccess: (result) => {
      const { backup_id } = result;
      const msg = `Updated ${template.relative_path}`;
      if (backup_id) {
        toast.success(msg, {
          action: {
            label: 'Undo',
            onClick: () => {
              void rollback(backup_id, projectPath)
                .then(() => {
                  toast.success('Change undone');
                  onApplied();
                })
                .catch((err) => toast.error(`Undo failed: ${err}`));
            },
          },
        });
      } else {
        toast.success(msg);
      }
      result.warnings.forEach((w) => toast.warning(w));
      onApplied();
      onClose();
    },
    onError: (err) => setError(err),
  });

  const buildChange = (): EnvChange | null => {
    const base = { template: template.relative_path };
    if (mode === 'remove' && row)
      return { action: 'remove_variable', ...base, variable: row.variable };
    if (mode === 'edit' && row)
      return { action: 'edit_value', ...base, variable: row.variable, value };
    if (mode === 'add') {
      if (!name.trim()) return null;
      return { action: 'add_variable', ...base, variable: name.trim(), value };
    }
    if (mode === 'repoint' && row && target) {
      return {
        action: 'repoint',
        ...base,
        variable: row.variable,
        item_id: target.itemId,
        field: target.field,
      };
    }
    return null;
  };

  // Remove skips the form: preview on open.
  useEffect(() => {
    if (mode !== 'remove' || !row) return;
    previewMutation.mutate({
      action: 'remove_variable',
      template: template.relative_path,
      variable: row.variable,
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const title = {
    edit: `Edit ${row?.variable}`,
    repoint: `Repoint ${row?.variable}`,
    add: `Add variable to ${template.relative_path}`,
    remove: `Remove ${row?.variable}`,
  }[mode];

  const next = buildChange();

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="max-w-xl">
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription>
            {stage === 'form' ? template.relative_path : 'Review the change before it is applied.'}
          </DialogDescription>
        </DialogHeader>

        {stage === 'form' && (
          <div className="space-y-3">
            {mode === 'add' && (
              <div className="space-y-1.5">
                <Label htmlFor="env-name">Variable name</Label>
                <Input
                  id="env-name"
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  className="font-mono"
                  placeholder="API_URL"
                />
              </div>
            )}
            {(mode === 'edit' || mode === 'add') && (
              <div className="space-y-1.5">
                <Label htmlFor="env-value">Value</Label>
                <Input
                  id="env-value"
                  type="password"
                  autoComplete="off"
                  value={value}
                  onChange={(e) => setValue(e.target.value)}
                  placeholder={mode === 'add' ? 'Leave empty to write KEY=' : undefined}
                />
                <p className="text-xs text-muted-foreground">
                  Stored in the project's 1Password item.
                </p>
              </div>
            )}
            {mode === 'repoint' && <RepointPicker onChange={setTarget} />}
          </div>
        )}

        {stage === 'preview' && preview && (
          <div className="space-y-3">
            <DiffBlock diff={preview.diff} />
            {preview.vault_changes.length > 0 && (
              <div>
                <h4 className="text-xs font-medium mb-1">1Password changes</h4>
                <ul className="list-disc pl-4 text-xs text-muted-foreground space-y-0.5">
                  {preview.vault_changes.map((c, i) => (
                    <li key={i}>{c}</li>
                  ))}
                </ul>
              </div>
            )}
            {preview.affected.length > 0 && (
              <div>
                <h4 className="text-xs font-medium mb-1">Also used by</h4>
                <ul className="list-disc pl-4 text-xs text-muted-foreground space-y-0.5">
                  {preview.affected.map((a, i) => (
                    <li key={i}>{a}</li>
                  ))}
                </ul>
              </div>
            )}
          </div>
        )}

        {error != null && (
          <OnePasswordErrorState
            error={error}
            onRetry={() => {
              setError(null);
              if (stage === 'preview' && change) applyMutation.mutate(change);
              else if (next) previewMutation.mutate(next);
            }}
          />
        )}

        <DialogFooter>
          <Button variant="outline" onClick={onClose}>
            Cancel
          </Button>
          {stage === 'form' ? (
            <Button
              disabled={!next || previewMutation.isPending}
              onClick={() => next && previewMutation.mutate(next)}
            >
              Preview
            </Button>
          ) : (
            <Button
              disabled={!change || applyMutation.isPending}
              onClick={() => change && applyMutation.mutate(change)}
            >
              {applyMutation.isPending ? 'Applying...' : 'Apply'}
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function TemplateTable({
  template,
  onAction,
}: {
  template: EnvTemplate;
  onAction: (mode: FlowMode, row?: EnvRow) => void;
}) {
  return (
    <div className="rounded-md border border-border overflow-hidden">
      <div className="flex items-center justify-between gap-3 px-3 py-2 bg-muted/30 border-b border-border">
        <div className="min-w-0">
          <div className="text-sm font-medium font-mono truncate">{template.relative_path}</div>
          <CopyText text={template.run_command} />
        </div>
        <Button size="sm" variant="outline" onClick={() => onAction('add')}>
          <Plus className="h-3.5 w-3.5" />
          Add variable
        </Button>
      </div>
      <table className="w-full text-xs">
        <thead>
          <tr className="text-left text-muted-foreground border-b border-border">
            <th className="px-3 py-1.5 font-medium">Variable</th>
            <th className="px-3 py-1.5 font-medium">Kind</th>
            <th className="px-3 py-1.5 font-medium">Target</th>
            <th className="px-3 py-1.5 font-medium">Field</th>
            <th className="px-3 py-1.5 font-medium">Resolves</th>
            <th className="px-3 py-1.5" />
          </tr>
        </thead>
        <tbody>
          {template.rows.map((row) => {
            const isRef = row.kind !== 'literal' && row.kind !== 'empty_literal';
            const kind = kindLabel[row.kind];
            return (
              <tr key={row.line} className="border-b border-border/50 last:border-0">
                <td className="px-3 py-1.5 font-mono">{row.variable}</td>
                <td className="px-3 py-1.5">
                  <span className={cn('rounded px-1.5 py-0.5 text-[10px]', kind.className)}>
                    {kind.label}
                  </span>
                </td>
                <td className="px-3 py-1.5 font-mono max-w-[180px] truncate">
                  {isRef ? (row.item_title ?? row.item_id ?? '') : (row.literal ?? '')}
                </td>
                <td className="px-3 py-1.5 font-mono text-muted-foreground">{row.field ?? ''}</td>
                <td className="px-3 py-1.5">
                  {row.resolves === true && <Check className="h-3.5 w-3.5 text-green-500" />}
                  {row.resolves === false && (
                    <span
                      className="flex items-center gap-1 text-red-500"
                      title={row.problem ?? 'Does not resolve'}
                    >
                      <X className="h-3.5 w-3.5" />
                      <span className="truncate max-w-[140px]">{row.problem ?? 'broken'}</span>
                    </span>
                  )}
                </td>
                <td className="px-3 py-1.5">
                  <div className="flex items-center justify-end gap-1">
                    {row.kind === 'project_value' && (
                      <button
                        type="button"
                        title="Edit value"
                        onClick={() => onAction('edit', row)}
                        className="p-1 rounded hover:bg-muted text-muted-foreground hover:text-foreground"
                      >
                        <Pencil className="h-3.5 w-3.5" />
                      </button>
                    )}
                    {row.kind === 'provider_key' && (
                      <span className="text-[10px] text-muted-foreground">Rotate from AI Keys</span>
                    )}
                    <button
                      type="button"
                      title="Repoint"
                      onClick={() => onAction('repoint', row)}
                      className="p-1 rounded hover:bg-muted text-muted-foreground hover:text-foreground"
                    >
                      <Link2 className="h-3.5 w-3.5" />
                    </button>
                    <button
                      type="button"
                      title="Remove"
                      onClick={() => onAction('remove', row)}
                      className="p-1 rounded hover:bg-destructive/10 text-muted-foreground hover:text-destructive"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </button>
                  </div>
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

export function ProjectEnvPanel({ projectId }: { projectId: string }) {
  const queryClient = useQueryClient();
  const [expanded, setExpanded] = useState(true);
  const [flow, setFlow] = useState<Flow | null>(null);

  const {
    data: env,
    error,
    refetch,
  } = useQuery({
    queryKey: ['project-env', projectId],
    queryFn: () => getProjectEnv(projectId),
  });

  if (error) {
    return (
      <div className="tars-panel rounded-lg p-4">
        <OnePasswordErrorState error={error} onRetry={() => void refetch()} />
      </div>
    );
  }
  if (!env || env.templates.length === 0) return null;

  return (
    <div className="tars-panel rounded-lg overflow-hidden">
      <div className="flex items-center px-4 py-3 bg-muted/30 border-b border-border">
        <button
          type="button"
          onClick={() => setExpanded(!expanded)}
          className="flex items-center gap-3 hover:text-primary transition-colors"
        >
          {expanded ? (
            <ChevronDown className="h-4 w-4 text-muted-foreground" />
          ) : (
            <ChevronRight className="h-4 w-4 text-muted-foreground" />
          )}
          <span className="font-medium">Environment</span>
          <span className="text-xs text-muted-foreground bg-muted px-2 py-0.5 rounded-full">
            {env.templates.length}
          </span>
        </button>
      </div>
      {expanded && (
        <div className="p-4 space-y-4">
          {env.templates.map((t) => (
            <TemplateTable
              key={t.path}
              template={t}
              onAction={(mode, row) => setFlow({ mode, template: t, row })}
            />
          ))}
        </div>
      )}
      {flow && (
        <ChangeDialog
          key={`${flow.mode}:${flow.template.path}:${flow.row?.line ?? ''}`}
          flow={flow}
          projectId={projectId}
          projectPath={env.project_path}
          onClose={() => setFlow(null)}
          onApplied={() => {
            void queryClient.invalidateQueries({ queryKey: ['project-env', projectId] });
          }}
        />
      )}
    </div>
  );
}
