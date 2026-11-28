import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { BrowserRouter, Routes, Route, Navigate } from 'react-router-dom';
import { useEffect, lazy, Suspense } from 'react';
import { Toaster } from 'sonner';
import { MainLayout } from './pages/MainLayout';
import { useUIStore } from './stores/ui-store';
import './App.css';

// Eagerly load frequently accessed pages
import { ProjectsPage } from './pages/ProjectsPage';
import { ProfilesPage } from './pages/ProfilesPage';

// Lazy load larger/less frequently accessed pages for better initial load
const SkillsPage = lazy(() =>
  import('./pages/SkillsPage').then((m) => ({ default: m.SkillsPage }))
);
const SkillLibraryPage = lazy(() =>
  import('./pages/SkillLibraryPage').then((m) => ({ default: m.SkillLibraryPage }))
);
const InventoryPage = lazy(() =>
  import('./pages/InventoryPage').then((m) => ({ default: m.InventoryPage }))
);
const AgentsPage = lazy(() =>
  import('./pages/AgentsPage').then((m) => ({ default: m.AgentsPage }))
);
const CommandsPage = lazy(() =>
  import('./pages/CommandsPage').then((m) => ({ default: m.CommandsPage }))
);
const HooksPage = lazy(() => import('./pages/HooksPage').then((m) => ({ default: m.HooksPage })));
const McpPage = lazy(() => import('./pages/McpPage').then((m) => ({ default: m.McpPage })));
const PluginsPage = lazy(() =>
  import('./pages/PluginsPage').then((m) => ({ default: m.PluginsPage }))
);
const CasePage = lazy(() => import('./pages/CasePage').then((m) => ({ default: m.CasePage })));
const PromptsPage = lazy(() =>
  import('./pages/PromptsPage').then((m) => ({ default: m.PromptsPage }))
);
const BeaconPage = lazy(() =>
  import('./pages/BeaconPage').then((m) => ({ default: m.BeaconPage }))
);
const UpdatesPage = lazy(() =>
  import('./pages/UpdatesPage').then((m) => ({ default: m.UpdatesPage }))
);
const SettingsPage = lazy(() =>
  import('./pages/SettingsPage').then((m) => ({ default: m.SettingsPage }))
);
const UsagePage = lazy(() => import('./pages/UsagePage').then((m) => ({ default: m.UsagePage })));
const ClaudeSettingsPage = lazy(() =>
  import('./pages/ClaudeSettingsPage').then((m) => ({ default: m.ClaudeSettingsPage }))
);
const CodexSettingsPage = lazy(() =>
  import('./pages/CodexSettingsPage').then((m) => ({ default: m.CodexSettingsPage }))
);
const GalleryPage = lazy(() =>
  import('./pages/GalleryPage').then((m) => ({ default: m.GalleryPage }))
);
const ApiKeysPage = lazy(() =>
  import('./pages/ApiKeysPage').then((m) => ({ default: m.ApiKeysPage }))
);
const UranusPage = lazy(() =>
  import('./pages/UranusPage').then((m) => ({ default: m.UranusPage }))
);
const DeveloperPage = lazy(() =>
  import('./pages/DeveloperPage').then((m) => ({ default: m.DeveloperPage }))
);
const RuntimesPage = lazy(() =>
  import('./pages/RuntimesPage').then((m) => ({ default: m.RuntimesPage }))
);

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      staleTime: 1000 * 60, // 1 minute
      retry: 1,
    },
    // Reveal results and secret inputs live in mutation state; drop them as
    // soon as no component observes the mutation instead of after 5 minutes.
    mutations: {
      gcTime: 0,
    },
  },
});

function ThemeProvider({ children }: { children: React.ReactNode }) {
  const theme = useUIStore((state) => state.theme);

  useEffect(() => {
    const root = window.document.documentElement;

    const applyTheme = () => {
      root.classList.remove('light', 'dark');

      if (theme === 'system') {
        const systemTheme = window.matchMedia('(prefers-color-scheme: dark)').matches
          ? 'dark'
          : 'light';
        root.classList.add(systemTheme);
      } else {
        root.classList.add(theme);
      }
    };

    // Apply theme immediately
    applyTheme();

    // Listen for system theme changes when in 'system' mode
    const mediaQuery = window.matchMedia('(prefers-color-scheme: dark)');
    const handleSystemChange = () => {
      if (theme === 'system') {
        applyTheme();
      }
    };

    mediaQuery.addEventListener('change', handleSystemChange);
    return () => mediaQuery.removeEventListener('change', handleSystemChange);
  }, [theme]);

  return <>{children}</>;
}

// Loading fallback for lazy-loaded pages
function PageLoader() {
  return (
    <div className="flex items-center justify-center h-full">
      <div className="animate-pulse text-muted-foreground">Loading...</div>
    </div>
  );
}

function App() {
  const theme = useUIStore((state) => state.theme);

  return (
    <QueryClientProvider client={queryClient}>
      <ThemeProvider>
        <BrowserRouter>
          <Routes>
            <Route path="/" element={<MainLayout />}>
              <Route index element={<Navigate to="/gallery" replace />} />
              <Route path="projects" element={<ProjectsPage />} />
              <Route path="bundles" element={<ProfilesPage />} />
              <Route path="profiles" element={<Navigate to="/bundles" replace />} />
              <Route
                path="gallery"
                element={
                  <Suspense fallback={<PageLoader />}>
                    <GalleryPage />
                  </Suspense>
                }
              />
              <Route
                path="inventory"
                element={
                  <Suspense fallback={<PageLoader />}>
                    <InventoryPage />
                  </Suspense>
                }
              />
              <Route
                path="skills"
                element={
                  <Suspense fallback={<PageLoader />}>
                    <SkillsPage />
                  </Suspense>
                }
              />
              <Route
                path="skill-library"
                element={
                  <Suspense fallback={<PageLoader />}>
                    <SkillLibraryPage />
                  </Suspense>
                }
              />
              <Route
                path="agents"
                element={
                  <Suspense fallback={<PageLoader />}>
                    <AgentsPage />
                  </Suspense>
                }
              />
              <Route
                path="commands"
                element={
                  <Suspense fallback={<PageLoader />}>
                    <CommandsPage />
                  </Suspense>
                }
              />
              <Route
                path="hooks"
                element={
                  <Suspense fallback={<PageLoader />}>
                    <HooksPage />
                  </Suspense>
                }
              />
              <Route
                path="mcp"
                element={
                  <Suspense fallback={<PageLoader />}>
                    <McpPage />
                  </Suspense>
                }
              />
              <Route
                path="plugins"
                element={
                  <Suspense fallback={<PageLoader />}>
                    <PluginsPage />
                  </Suspense>
                }
              />
              <Route
                path="case"
                element={
                  <Suspense fallback={<PageLoader />}>
                    <CasePage />
                  </Suspense>
                }
              />
              <Route
                path="case/:section"
                element={
                  <Suspense fallback={<PageLoader />}>
                    <CasePage />
                  </Suspense>
                }
              />
              <Route
                path="prompts"
                element={
                  <Suspense fallback={<PageLoader />}>
                    <PromptsPage />
                  </Suspense>
                }
              />
              <Route
                path="beacon"
                element={
                  <Suspense fallback={<PageLoader />}>
                    <BeaconPage />
                  </Suspense>
                }
              />
              <Route
                path="updates"
                element={
                  <Suspense fallback={<PageLoader />}>
                    <UpdatesPage />
                  </Suspense>
                }
              />
              <Route
                path="settings"
                element={
                  <Suspense fallback={<PageLoader />}>
                    <SettingsPage />
                  </Suspense>
                }
              />
              <Route
                path="api-keys"
                element={
                  <Suspense fallback={<PageLoader />}>
                    <ApiKeysPage />
                  </Suspense>
                }
              />
              <Route
                path="uranus"
                element={
                  <Suspense fallback={<PageLoader />}>
                    <UranusPage />
                  </Suspense>
                }
              />
              <Route
                path="developer"
                element={
                  <Suspense fallback={<PageLoader />}>
                    <DeveloperPage />
                  </Suspense>
                }
              />
              <Route
                path="runtimes"
                element={
                  <Suspense fallback={<PageLoader />}>
                    <RuntimesPage />
                  </Suspense>
                }
              />
              <Route
                path="runtimes/claude-code"
                element={
                  <Suspense fallback={<PageLoader />}>
                    <ClaudeSettingsPage />
                  </Suspense>
                }
              />
              <Route
                path="runtimes/codex"
                element={
                  <Suspense fallback={<PageLoader />}>
                    <CodexSettingsPage />
                  </Suspense>
                }
              />
              <Route
                path="claude-settings"
                element={<Navigate to="/runtimes/claude-code" replace />}
              />
              <Route
                path="usage"
                element={
                  <Suspense fallback={<PageLoader />}>
                    <UsagePage />
                  </Suspense>
                }
              />
            </Route>
          </Routes>
        </BrowserRouter>
        <Toaster theme={theme === 'system' ? 'system' : theme} position="bottom-right" richColors />
      </ThemeProvider>
    </QueryClientProvider>
  );
}

export default App;
