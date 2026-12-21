import { useMediaQuery } from "../lib/hooks.ts";
import { useEffect, useState } from "react";
import { NavLink, Outlet, useNavigate } from "react-router-dom";
import {
  Bell,
  Flag,
  LayoutDashboard,
  ListChecks,
  LogOut,
  Moon,
  Package,
  PanelLeftClose,
  PanelLeftOpen,
  Settings,
  Shapes,
  Sun,
  Ticket,
  Wallet,
  Workflow,
  type LucideIcon,
} from "lucide-react";
import { useTheme } from "../themes/ThemeContext.tsx";
import { useAuth } from "../features/auth/AuthContext.tsx";
import { useEventStream, type StreamStatus } from "../api/sse.ts";
import { canLeave, guardLinkClick } from "../lib/navigationGuard.ts";
import { useWaitingJobs } from "../api/queries.ts";
import ReportIssueModal from "../features/github/ReportIssueModal.tsx";

interface NavItem {
  to: string;
  label: string;
  icon: LucideIcon;
  /** Shows a count badge (e.g. jobs waiting on the user). */
  badge?: number;
}

const NAV_ITEMS: NavItem[] = [
  { to: "/", label: "Dashboard", icon: LayoutDashboard },
  { to: "/action-needed", label: "Action Needed", icon: Bell },
  { to: "/workflows", label: "Workflows", icon: Workflow },
  { to: "/types", label: "Types", icon: Shapes },
  { to: "/jobs", label: "Jobs & History", icon: ListChecks },
  { to: "/finance", label: "Finance", icon: Wallet },
  { to: "/packages", label: "Packages", icon: Package },
  { to: "/events", label: "Events", icon: Ticket },
  { to: "/settings", label: "Settings", icon: Settings },
];

const COLLAPSED_KEY = "caviar.sidebar.collapsed";

function readCollapsed(): boolean {
  try {
    return localStorage.getItem(COLLAPSED_KEY) === "true";
  } catch {
    return false;
  }
}

export default function AppShell() {
  // The saved preference applies on wide screens; narrow ones start collapsed so the
  // page keeps its width, and their toggle is not remembered.
  const wide = useMediaQuery("(min-width: 1280px)");
  const [wideCollapsed, setWideCollapsed] = useState(readCollapsed);
  const [narrowCollapsed, setNarrowCollapsed] = useState(true);
  const collapsed = wide ? wideCollapsed : narrowCollapsed;
  const setCollapsed = wide ? setWideCollapsed : setNarrowCollapsed;
  const { theme, cycleTheme } = useTheme();
  const { logout } = useAuth();
  const [reportOpen, setReportOpen] = useState(false);
  const navigate = useNavigate();
  const stream = useEventStream();
  const waiting = useWaitingJobs().data?.waiting_user_count ?? 0;

  useEffect(() => {
    try {
      localStorage.setItem(COLLAPSED_KEY, String(wideCollapsed));
    } catch {
      // Ignore unavailable storage.
    }
  }, [wideCollapsed]);

  const ThemeIcon = theme === "one-light" ? Moon : Sun;
  const themeLabel = theme === "one-light" ? "Switch to dark theme" : "Switch to light theme";

  return (
    <div className="flex h-full min-w-[768px] bg-canvas text-primary">
      <aside
        className={`flex shrink-0 flex-col border-r border-subtle bg-chrome transition-[width] duration-150 ${
          collapsed ? "w-14" : "w-[220px]"
        }`}
      >
        <div className="flex h-12 items-center gap-2 border-b border-subtle px-4">
          <img src="/caviar-256.png" alt="" aria-hidden="true" className="size-6 shrink-0 rounded object-contain" />
          {!collapsed && <span className="font-semibold tracking-wide text-bright">Caviar</span>}
        </div>

        <nav className="flex flex-1 flex-col gap-0.5 p-2" aria-label="Main">
          {NAV_ITEMS.map(({ to, label, icon: Icon, badge: fixedBadge }) => {
            const badge = to === "/action-needed" ? waiting : fixedBadge;
            return (
            <NavLink
              key={to}
              to={to}
              end={to === "/"}
              onClick={(e) => guardLinkClick(e, to)}
              title={collapsed ? label : undefined}
              aria-label={collapsed ? label : undefined}
              className={({ isActive }) =>
                `relative flex h-9 items-center gap-3 rounded px-2.5 transition-colors ${
                  isActive
                    ? "bg-elevated text-bright shadow-[inset_2px_0_0_var(--accent-blue)]"
                    : "text-primary hover:bg-hover hover:text-bright"
                }`
              }
            >
              <Icon className="size-4 shrink-0" aria-hidden />
              {!collapsed && <span className="truncate">{label}</span>}
              {badge !== undefined && badge > 0 && (
                <span
                  className={`rounded-full bg-accent-amber px-1.5 font-mono text-[11px] leading-4 font-semibold text-canvas ${
                    collapsed ? "absolute top-1 right-1" : "ml-auto"
                  }`}
                >
                  {badge}
                </span>
              )}
            </NavLink>
            );
          })}
        </nav>

        <div className="flex flex-col gap-0.5 border-t border-subtle p-2">
          <SidebarButton icon={Flag} label="Report" collapsed={collapsed} onClick={() => setReportOpen(true)} />
          <SidebarButton icon={ThemeIcon} label={themeLabel} collapsed={collapsed} onClick={cycleTheme} />
          <SidebarButton
            icon={LogOut}
            label="Log out"
            collapsed={collapsed}
            onClick={() => {
              if (!canLeave("/login")) return;
              void logout().finally(() => navigate("/login", { replace: true }));
            }}
          />
          <SidebarButton
            icon={collapsed ? PanelLeftOpen : PanelLeftClose}
            label={collapsed ? "Expand sidebar" : "Collapse sidebar"}
            collapsed={collapsed}
            onClick={() => setCollapsed((c) => !c)}
          />
          <ConnectionDot status={stream} collapsed={collapsed} />
        </div>
      </aside>

      {/* Fills all remaining width: no max-width wrapper, so ultra-wide screens are used fully. */}
      <main className="flex min-w-0 flex-1 flex-col overflow-auto">
        <Outlet />
      </main>
      {reportOpen && <ReportIssueModal onClose={() => setReportOpen(false)} />}
    </div>
  );
}

function SidebarButton({
  icon: Icon,
  label,
  collapsed,
  onClick,
}: {
  icon: LucideIcon;
  label: string;
  collapsed: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      title={collapsed ? label : undefined}
      aria-label={label}
      className="flex h-9 items-center gap-3 rounded px-2.5 text-muted transition-colors hover:bg-hover hover:text-bright"
    >
      <Icon className="size-4 shrink-0" aria-hidden />
      {!collapsed && <span className="truncate">{label}</span>}
    </button>
  );
}

const STREAM_LABELS: Record<StreamStatus, string> = {
  connecting: "Connecting to live updates…",
  connected: "Live updates connected",
  reconnecting: "Live updates reconnecting…",
};

function ConnectionDot({ status, collapsed }: { status: StreamStatus; collapsed: boolean }) {
  const color = status === "connected" ? "bg-accent-green" : "bg-accent-amber";
  const version = `v${__APP_VERSION__}`;
  return (
    <div
      className="flex h-7 items-center gap-3 px-2.5 text-[11px] text-muted"
      title={`${STREAM_LABELS[status]} · ${version}`}
      role="status"
      aria-label={STREAM_LABELS[status]}
    >
      <span className={`ml-[5px] size-1.5 shrink-0 rounded-full ${color} ${status === "connected" ? "" : "animate-pulse"}`} />
      {!collapsed && (
        <>
          <span className="truncate">{status === "connected" ? "Live" : "Reconnecting…"}</span>
          <span className="ml-auto shrink-0 font-mono text-[10px] text-muted/80" title={`Caviar ${version}`}>
            {version}
          </span>
        </>
      )}
    </div>
  );
}
