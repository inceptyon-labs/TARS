import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen } from '../test/test-utils';
import { invoke } from '@tauri-apps/api/core';
import userEvent from '@testing-library/user-event';
import { ProjectSecretsPanel } from './ProjectSecretsPanel';
import type { ProjectSecretsResponse } from '../lib/types';

const invokeMock = vi.mocked(invoke);

const response: ProjectSecretsResponse = {
  item_id: 'item1',
  item_title: 'gulfcoasthackers',
  secrets: [],
  env_sections: [
    {
      id: 'common',
      label: 'common (same value in several files)',
      fields: [
        {
          id: 'common__DATABASE_URL',
          name: 'DATABASE_URL',
          reference: 'op://Dev/item1/common/DATABASE_URL',
        },
      ],
    },
  ],
  legacy_count: 2,
};

describe('ProjectSecretsPanel', () => {
  beforeEach(() => {
    invokeMock.mockReset();
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === 'list_project_secrets') return response;
      throw new Error(`unexpected ${cmd}`);
    });
  });

  it('shows imported env values and the not-yet-moved secrets', async () => {
    render(<ProjectSecretsPanel projectId="p1" />);
    await userEvent.click(screen.getByText('Secrets'));

    expect(await screen.findByText('DATABASE_URL')).toBeInTheDocument();
    expect(screen.getByText('common (same value in several files)')).toBeInTheDocument();
    expect(screen.getByText(/2 of this project's secrets are still/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Move to 1Password' })).toBeInTheDocument();
    expect(screen.queryByText(/No secrets stored/)).not.toBeInTheDocument();
  });
});
