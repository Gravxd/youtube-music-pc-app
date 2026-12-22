import { useState } from "react";
import {
  AudioLines,
  Crown,
  Disc3,
  Flame,
  Headphones,
  Moon,
  Music,
  Sparkles,
  User,
  type LucideIcon,
} from "lucide-react";
import type { AccountInfo, AppConfig } from "../types";

export interface AvatarPreset {
  id: string;
  label: string;
  gradient: string;
  icon: LucideIcon;
}

export const AVATAR_PRESETS: AvatarPreset[] = [
  {
    id: "vinyl",
    label: "Vinyl",
    gradient: "from-[#ff0033] to-[#9f1239]",
    icon: Disc3,
  },
  {
    id: "headphones",
    label: "Studio",
    gradient: "from-violet-500 to-indigo-700",
    icon: Headphones,
  },
  {
    id: "wave",
    label: "Wave",
    gradient: "from-sky-400 to-blue-700",
    icon: AudioLines,
  },
  {
    id: "flame",
    label: "Ember",
    gradient: "from-amber-400 to-orange-600",
    icon: Flame,
  },
  {
    id: "spark",
    label: "Mint",
    gradient: "from-emerald-400 to-teal-700",
    icon: Sparkles,
  },
  {
    id: "moon",
    label: "Midnight",
    gradient: "from-slate-500 to-indigo-900",
    icon: Moon,
  },
  {
    id: "crown",
    label: "Gold",
    gradient: "from-yellow-400 to-amber-600",
    icon: Crown,
  },
  {
    id: "music",
    label: "Pulse",
    gradient: "from-fuchsia-500 to-pink-700",
    icon: Music,
  },
];

const HONORIFICS = new Set(["mr", "mrs", "ms", "miss", "mx", "dr", "prof", "sir"]);

/**
 * Extracts a clean first name from a Google account display name while preserving
 * hyphenated or apostrophe first names (e.g. "Mary-Jane Watson" -> "Mary-Jane",
 * "Dr. Anne-Marie Lee" -> "Anne-Marie", "Harry Grav" -> "Harry").
 */
export function extractFirstName(fullName: string | null | undefined): string | null {
  if (!fullName) return null;
  let cleaned = fullName.trim().replace(/\s+/g, " ");
  if (!cleaned) return null;

  // Handle email-like strings gracefully
  if (!cleaned.includes(" ") && cleaned.includes("@")) {
    cleaned = cleaned.split("@")[0].replace(/[._]+/g, " ").trim();
  }

  const tokens = cleaned.split(" ").filter(Boolean);
  if (tokens.length === 0) return null;

  let first = tokens[0];
  const bare = first.replace(/\.+$/, "").toLowerCase();
  if (tokens.length > 1 && HONORIFICS.has(bare)) {
    first = tokens[1];
  }

  // Strip stray outer punctuation while keeping internal hyphens/apostrophes
  const trimmed = first.replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, "");
  return trimmed || first;
}

/** Returns the user's preferred local display name, defaulting to their extracted Google first name. */
export function getDisplayName(
  config: Pick<AppConfig, "display_name"> | null | undefined,
  account: Pick<AccountInfo, "name">
): string | null {
  const custom = config?.display_name?.trim();
  if (custom) return custom;
  return extractFirstName(account.name);
}

/** Returns 1-2 crisp uppercase initials for monogram avatars. */
export function getInitials(name: string | null | undefined): string {
  if (!name) return "U";
  const parts = name
    .trim()
    .split(/[\s-]+/)
    .map((p) => p.replace(/^[^\p{L}\p{N}]+/u, ""))
    .filter(Boolean);
  if (parts.length === 0) return "U";
  if (parts.length === 1) return parts[0][0].toUpperCase();
  return `${parts[0][0]}${parts[1][0]}`.toUpperCase();
}

export function UserAvatar({
  account,
  config,
  size = "sm",
  className = "",
}: {
  account: Pick<AccountInfo, "name" | "avatar_url">;
  config?: Pick<AppConfig, "display_name" | "avatar_preset"> | null;
  size?: "xs" | "sm" | "md" | "lg";
  className?: string;
}) {
  const [imgFailed, setImgFailed] = useState<string | null>(null);
  const presetId = config?.avatar_preset ?? null;
  const displayName = getDisplayName(config, account) ?? account.name;
  const initials = getInitials(displayName);

  const dims =
    size === "xs"
      ? { box: "w-5 h-5", icon: "w-3 h-3", text: "text-[0.62rem]" }
      : size === "sm"
        ? { box: "w-6 h-6", icon: "w-3.5 h-3.5", text: "text-[0.68rem]" }
        : size === "md"
          ? { box: "w-11 h-11", icon: "w-5 h-5", text: "text-sm" }
          : { box: "w-14 h-14", icon: "w-6 h-6", text: "text-base" };

  if (presetId && presetId !== "google") {
    if (presetId === "initials") {
      return (
        <span
          className={`${dims.box} rounded-full bg-accent text-white font-bold flex items-center justify-center shrink-0 select-none ${dims.text} ${className}`}
        >
          {initials}
        </span>
      );
    }
    const preset = AVATAR_PRESETS.find((p) => p.id === presetId);
    if (preset) {
      const Icon = preset.icon;
      return (
        <span
          className={`${dims.box} rounded-full bg-gradient-to-br ${preset.gradient} text-white flex items-center justify-center shrink-0 shadow-sm ${className}`}
        >
          <Icon className={dims.icon} />
        </span>
      );
    }
  }

  if (account.avatar_url && imgFailed !== account.avatar_url) {
    return (
      <img
        src={account.avatar_url}
        alt=""
        onError={() => setImgFailed(account.avatar_url)}
        className={`${dims.box} rounded-full object-cover shrink-0 bg-surface-2 ${className}`}
      />
    );
  }

  return (
    <span
      className={`${dims.box} rounded-full bg-accent text-white font-bold flex items-center justify-center shrink-0 select-none ${dims.text} ${className}`}
    >
      {displayName ? initials : <User className={dims.icon} />}
    </span>
  );
}
