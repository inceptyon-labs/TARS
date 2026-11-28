import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, within } from '../test/test-utils';
import { invoke } from '@tauri-apps/api/core';
import { ProjectEnvPanel } from './ProjectEnvPanel';
import userEvent from '@testing-library/user-event';
import type { EnvFileStatus, ImportPlanSummary, ProjectEnv } from '../lib/ipc';

const invokeMock = vi.mocked(invoke);

const env: ProjectEnv = {
  repo: 'demo',
  project_path: '/tmp/demo',
  project_item_id: null,
  templates: [
    {
      path: '/tmp/demo/env.op',
      relative_path: 'env.op',
      run_command: 'opr env.op <command>',
      rows: [
        {
          line: 1,
          variable: 'OPENAI_API_KEY',
          kind: 'provider_key',
          literal: null,
          reference: 'op://Dev/a/credential',
          item_id: 'a',
          item_title: 'OpenAI',
          field: 'credential',
          resolves: true,
          problem: null,
        },
        {
          line: 2,
          variable: 'DB_URL',
          kind: 'project_value',
          literal: null,
          reference: 'op://Dev/b/DB_URL',
          item_id: 'b',
          item_title: 'demo',
          field: 'DB_URL',
          resolves: false,
          problem: 'field not found',
        },
      ],
    },
  ],
};

const files: EnvFileStatus[] = [
  {
    relative_path: '.env',
    template: '.env.op',
    template_exists: false,
    is_symlink: true,
    keys: 3,
    errors: [],
    cross_checked: false,
  },
  {
    relative_path: '.env.bad',
    template: '.env.bad.op',
    template_exists: false,
    is_symlink: false,
    keys: 0,
    errors: ['line 2: not KEY=VALUE'],
    cross_checked: true,
  },
  {
    relative_path: 'env.op.src',
    template: 'env.op',
    template_exists: true,
    is_symlink: false,
    keys: 1,
    errors: [],
    cross_checked: true,
  },
];

const plan: ImportPlanSummary = {
  providers: [{ title: 'OpenAI', vault: 'Dev', existing: false, uses: ['OPENAI_API_KEY'] }],
  projects: [{ repo: 'demo', existing: true, sections: [{ label: 'env', fields: 2 }] }],
  private_keys: [],
  unmapped_api_keys: [],
  keep: [],
  refused: [],
  not_cross_checked: [],
  files_ok: 1,
};

describe('ProjectEnvPanel', () => {
  beforeEach(() => {
    invokeMock.mockReset();
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === 'project_env_files') return files;
      if (cmd === 'plan_project_env_import') return plan;
      return env;
    });
  });

  it('renders rows with kind badges and broken references', async () => {
    render(<ProjectEnvPanel projectId="p1" />);
    expect(await screen.findByText('OPENAI_API_KEY')).toBeInTheDocument();
    expect(screen.getByText('provider key')).toBeInTheDocument();
    expect(screen.getByText('project value')).toBeInTheDocument();
    expect(screen.getByText('field not found')).toBeInTheDocument();
    expect(screen.getByText('opr env.op <command>')).toBeInTheDocument();
  });

  it('lists importable files and disables refused ones', async () => {
    render(<ProjectEnvPanel projectId="p1" />);
    expect(await screen.findByText('3 keys')).toBeInTheDocument();
    expect(screen.getByText('symlink')).toBeInTheDocument();
    expect(screen.getByText('not cross-checked (node missing)')).toBeInTheDocument();
    expect(screen.getByText('line 2: not KEY=VALUE')).toBeInTheDocument();
    expect(screen.getByLabelText('Select .env.bad')).toBeDisabled();
    expect(screen.queryByText('env.op.src')).not.toBeInTheDocument();
  });

  it('shows the plan in the preview dialog', async () => {
    const user = userEvent.setup();
    render(<ProjectEnvPanel projectId="p1" />);
    await user.click(await screen.findByLabelText('Select .env'));
    await user.click(screen.getByRole('button', { name: /Preview import/ }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('OpenAI')).toBeInTheDocument();
    expect(within(dialog).getByText('new')).toBeInTheDocument();
    expect(within(dialog).getByText('env: 2 fields')).toBeInTheDocument();
    expect(within(dialog).getByLabelText(/Move the originals/)).toBeChecked();
  });
});
