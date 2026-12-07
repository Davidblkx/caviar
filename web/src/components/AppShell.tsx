import { useEffect, useState } from "react";
import { NavLink, Outlet } from "react-router-dom";
import {
  Bell,
  Briefcase,
  LayoutDashboard,
  ListChecks,
  LogOut,
  Moon,
  Package,
  PanelLeftClose,
  PanelLeftOpen,
  Settings,
  Sun,
  Wallet,
  Workflow,
  type LucideIcon,
} from "lucide-react";
import { useTheme } from "../themes/ThemeContext.tsx";

interface NavItem {
  to: string;
  label: string;
  icon: LucideIcon;
  /** Shows a count badge (e.g. jobs waiting on the user). */
  badge?: number;
}

const NAV_ITEMS: NavItem[] = [
  { to: "/", label: "Dashboard", icon: LayoutDashboard },
  // Badge count is wired to the waiting-user job count in M3.1.
  { to: "/action-needed", label: "Action Needed", icon: Bell, badge: 0 },
  { to: "/workflows", label: "Workflows", icon: Workflow },
  { to: "/jobs", label: "Jobs & History", icon: ListChecks },
  { to: "/finance", label: "Finance", icon: Wallet },
  { to: "/packages", label: "Packages", icon: Package },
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
  const [collapsed, setCollapsed] = useState(readCollapsed);
  const { theme, cycleTheme } = useTheme();

  useEffect(() => {
    try {
      localStorage.setItem(COLLAPSED_KEY, String(collapsed));
    } catch {
      // Ignore unavailable storage.
    }
  }, [collapsed]);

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
          <Briefcase className="size-5 shrink-0 text-accent-blue" aria-hidden />
          {!collapsed && <span className="font-semibold tracking-wide text-bright">Caviar</span>}
        </div>

        <nav className="flex flex-1 flex-col gap-0.5 p-2" aria-label="Main">
          {NAV_ITEMS.map(({ to, label, icon: Icon, badge }) => (
            <NavLink
              key={to}
              to={to}
              end={to === "/"}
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
          ))}
        </nav>

        <div className="flex flex-col gap-0.5 border-t border-subtle p-2">
          <SidebarButton icon={ThemeIcon} label={themeLabel} collapsed={collapsed} onClick={cycleTheme} />
          {/* Logout is wired to DELETE /api/v1/auth/session in M3.1. */}
          <SidebarButton icon={LogOut} label="Log out" collapsed={collapsed} onClick={() => {}} />
          <SidebarButton
            icon={collapsed ? PanelLeftOpen : PanelLeftClose}
            label={collapsed ? "Expand sidebar" : "Collapse sidebar"}
            collapsed={collapsed}
            onClick={() => setCollapsed((c) => !c)}
          />
        </div>
      </aside>

      {/* Fills all remaining width: no max-width wrapper, so ultra-wide screens are used fully. */}
      <main className="flex min-w-0 flex-1 flex-col overflow-auto">
        <Outlet />
      </main>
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
