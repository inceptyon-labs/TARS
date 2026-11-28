import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen } from '../test/test-utils';
import { invoke } from '@tauri-apps/api/core';
import { ProjectEnvPanel } from './ProjectEnvPanel';
import type { ProjectEnv } from '../lib/ipc';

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

describe('ProjectEnvPanel', () => {
  beforeEach(() => {
    invokeMock.mockReset();
    invokeMock.mockResolvedValue(env);
  });

  it('renders rows with kind badges and broken references', async () => {
    render(<ProjectEnvPanel projectId="p1" />);
    expect(await screen.findByText('OPENAI_API_KEY')).toBeInTheDocument();
    expect(screen.getByText('provider key')).toBeInTheDocument();
    expect(screen.getByText('project value')).toBeInTheDocument();
    expect(screen.getByText('field not found')).toBeInTheDocument();
    expect(screen.getByText('opr env.op <command>')).toBeInTheDocument();
  });
});
