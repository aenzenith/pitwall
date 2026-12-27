<script setup lang="ts">
// Inline stroke icons; currentColor follows the button. Claude's own is components/ClaudeLogo.
withDefaults(
  defineProps<{
    name: "play" | "pull-request" | "stop" | "restart" | "back" | "search" | "external" | "window" | "power" | "plus" | "star" | "star-filled" | "chevron" | "settings" | "editor" | "folder" | "close" | "pencil" | "terminal" | "coffee" | "calendar" | "grid" | "pulse" | "chat" | "link" | "copy" | "check" | "server" | "speaker" | "info" | "fuel" | "sparkles" | "lock" | "tools" | "wifi-off" |"board" | "list" | "chevron-down" | "flag" | "shuffle" | "clock" | "eye" | "download" | "users" | "user" | "sun" | "moon" | "monitor" | "upload" | "more" | "grip" | "bell" | "trash" | "bell-off" | "filter" | "skip" | "file" | "folder-open" | "minus" | "collapse" | "diff" | "files" | "source-control" | "commit" | "arrow-right" | "arrow-up-right" | "layout" | "split-right" | "split-down" | "maximize" | "minimize" | "powershell" | "shield" | "case" | "word" | "regex" | "laps" | "pause" | "zap" | "panel-dock" | "panel-float" | "panel-window" | "pin" | "fan-out" | "enter" | "sidebar" | "heading" | "list-ordered" | "checklist" | "quote" | "image" | "gauge" | "radio" | "phone" | "mail" | "reply" | "reply-all" | "forward" | "archive" | "paperclip" | "inbox" | "send" | "at" | "bold" | "italic" | "strike" | "code" | "smile" | "video" | "mic" | "globe";
    size?: number;
  }>(),
  { size: 15 },
);
</script>

<template>
  <svg :width="size" :height="size" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path v-if="name === 'play'" d="M8 5.5v13l10.5-6.5z" />
    <g v-else-if="name === 'smile'"><circle cx="12" cy="12" r="8.5" /><path d="M8.5 14.2a4.2 4.2 0 0 0 7 0" /><path d="M9.2 9.6v.6M14.8 9.6v.6" /></g>
    <g v-else-if="name === 'video'"><rect x="3" y="6.5" width="12.5" height="11" rx="2.2" /><path d="m15.5 11 5-3v8l-5-3" /></g>
    <g v-else-if="name === 'mic'"><rect x="9" y="3.5" width="6" height="11" rx="3" /><path d="M5.5 11.5a6.5 6.5 0 0 0 13 0M12 18v3" /></g>
    <g v-else-if="name === 'globe'"><circle cx="12" cy="12" r="8.5" /><path d="M3.5 12h17M12 3.5c5 5.2 5 11.8 0 17M12 3.5c-5 5.2-5 11.8 0 17" /></g>
    <g v-else-if="name === 'mail'"><rect x="3.5" y="5.5" width="17" height="13" rx="2.2" /><path d="m4.5 7 7.5 6 7.5-6" /></g>
    <g v-else-if="name === 'reply'"><path d="M9.5 7 4.5 12l5 5" /><path d="M4.5 12H14a5.5 5.5 0 0 1 5.5 5.5V19" /></g>
    <g v-else-if="name === 'reply-all'"><path d="M8.5 7 3.5 12l5 5" /><path d="M12.5 7l-5 5 5 5" /><path d="M7.5 12H15a5 5 0 0 1 5 5v2" /></g>
    <g v-else-if="name === 'forward'"><path d="m14.5 7 5 5-5 5" /><path d="M19.5 12H10a5.5 5.5 0 0 0-5.5 5.5V19" /></g>
    <g v-else-if="name === 'archive'"><rect x="3.5" y="4.5" width="17" height="4.5" rx="1.2" /><path d="M5 9v9a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V9" /><path d="M10 13h4" /></g>
    <path v-else-if="name === 'paperclip'" d="m20 11.5-7.8 7.8a4.6 4.6 0 0 1-6.5-6.5l8.1-8.1a3 3 0 0 1 4.3 4.3l-8.1 8.1a1.5 1.5 0 0 1-2.1-2.1l7.4-7.4" />
    <g v-else-if="name === 'inbox'"><path d="M3.5 13.5 6 5.5h12l2.5 8V18a1.5 1.5 0 0 1-1.5 1.5H5A1.5 1.5 0 0 1 3.5 18z" /><path d="M3.5 13.5h5l1.5 2.5h4l1.5-2.5h5" /></g>
    <g v-else-if="name === 'send'"><path d="M20.5 3.5 10 14" /><path d="m20.5 3.5-6.5 17-4-6.5-6.5-4z" /></g>
    <!-- The reply editor's marks (mail/MailEditor). -->
    <path v-else-if="name === 'bold'" d="M7.5 5h5.25a3.5 3.5 0 0 1 0 7H7.5zM7.5 12h6.25a3.5 3.5 0 0 1 0 7H7.5z" stroke-width="2.3" />
    <path v-else-if="name === 'italic'" d="M10.5 5h7M6.5 19h7M14 5l-4 14" />
    <g v-else-if="name === 'strike'"><path d="M4.5 12h15" /><path d="M16.6 7.6C16 5.9 14.3 5 12.1 5 9.6 5 7.6 6.3 7.6 8.4c0 1.5 1 2.5 2.7 3.1" /><path d="M7.6 16.4c.6 1.7 2.4 2.6 4.6 2.6 2.6 0 4.6-1.3 4.6-3.4 0-.9-.3-1.6-.9-2.1" /></g>
    <g v-else-if="name === 'code'"><path d="m8.5 7-5 5 5 5" /><path d="m15.5 7 5 5-5 5" /></g>
    <g v-else-if="name === 'at'"><circle cx="12" cy="12" r="3.6" /><path d="M15.6 12v1.4a2.6 2.6 0 0 0 5.2 0V12a8.8 8.8 0 1 0-3.5 7" /></g>
    <!-- The Overview: a dial, its needle on the road ahead. -->
    <g v-else-if="name === 'gauge'"><path d="M4.2 16.5a8.5 8.5 0 1 1 15.6 0" /><path d="m12 14 3.6-4.6" /><circle cx="12" cy="14.6" r="1.4" fill="currentColor" stroke="none" /></g>
    <!-- The checkpoint: a branch joining another, as a pull request's mark. -->
    <g v-else-if="name === 'pull-request'"><circle cx="18" cy="18" r="3" /><circle cx="6" cy="6" r="3" /><path d="M13 6h3a2 2 0 0 1 2 2v7M6 9v12" /></g>
    <rect v-else-if="name === 'stop'" x="6" y="6" width="12" height="12" rx="2" />
    <g v-else-if="name === 'restart'"><path d="M20 11a8 8 0 1 0-2.3 5.7" /><path d="M20 4v7h-7" /></g>
    <path v-else-if="name === 'external'" d="M14 4h6v6M20 4l-9 9M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4" />
    <g v-else-if="name === 'window'"><rect x="3" y="4.5" width="18" height="15" rx="2.5" /><path d="M3 9h18" /></g>
    <g v-else-if="name === 'power'"><path d="M12 3v8" /><path d="M6.3 6.8a8 8 0 1 0 11.4 0" /></g>
    <path v-else-if="name === 'plus'" d="M12 5v14M5 12h14" />
    <path v-else-if="name === 'star'" d="m12 3.5 2.6 5.3 5.9.9-4.3 4.1 1 5.8L12 16.9l-5.2 2.7 1-5.8-4.3-4.1 5.9-.9z" />
    <path v-else-if="name === 'star-filled'" d="m12 3.5 2.6 5.3 5.9.9-4.3 4.1 1 5.8L12 16.9l-5.2 2.7 1-5.8-4.3-4.1 5.9-.9z" fill="currentColor" />
    <path v-else-if="name === 'chevron'" d="m9 6 6 6-6 6" />
    <path v-else-if="name === 'chevron-down'" d="m6 9 6 6 6-6" />
    <path v-else-if="name === 'back'" d="m15 6-6 6 6 6" />
    <path v-else-if="name === 'arrow-right'" d="M5 12h14M13 6l6 6-6 6" />
    <path v-else-if="name === 'arrow-up-right'" d="M7 17 17 7M8.5 7H17v8.5" />
    <g v-else-if="name === 'search'"><circle cx="11" cy="11" r="6.5" /><path d="m20 20-4.2-4.2" /></g>
    <!-- A search's choices: match case (Aa), whole word (ab over its bracket), regular expression (.*). -->
    <g v-else-if="name === 'case'"><path d="M3 18 7.5 6 12 18M4.7 14h5.6" /><circle cx="17.5" cy="15" r="3" /><path d="M20.5 12v6" /></g>
    <g v-else-if="name === 'word'"><circle cx="7.5" cy="11.5" r="2.5" /><path d="M10 9v5M13 5.5V14" /><circle cx="15.5" cy="11.5" r="2.5" /><path d="M3 16.5V19h18v-2.5" /></g>
    <g v-else-if="name === 'regex'"><path d="M15 4v10M10.7 6.5l8.6 5M19.3 6.5l-8.6 5" /><circle cx="6" cy="18" r="1.8" fill="currentColor" stroke="none" /></g>
    <g v-else-if="name === 'settings'"><path d="M4 7h10M18 7h2M4 17h4M12 17h8" /><circle cx="16" cy="7" r="2" /><circle cx="10" cy="17" r="2" /></g>
    <g v-else-if="name === 'editor'"><path d="m8 8-4 4 4 4" /><path d="m16 8 4 4-4 4" /><path d="m13.5 5-3 14" /></g>
    <g v-else-if="name === 'terminal'"><path d="m5 7 5 5-5 5" /><path d="M13 18h6" /></g>
    <g v-else-if="name === 'powershell'"><path d="M7 5h14l-4 14H3z" /><path d="m8.5 9 3.5 3-4.5 3" /><path d="M12.5 15.5h3" /></g>
    <path v-else-if="name === 'shield'" d="M12 3.5 5 6.2v5.3c0 4.3 2.9 7.5 7 9 4.1-1.5 7-4.7 7-9V6.2z" />
    <path v-else-if="name === 'close'" d="M6.5 6.5l11 11M17.5 6.5l-11 11" />
    <g v-else-if="name === 'pencil'"><path d="M4.5 19.5h4l10-10a2.8 2.8 0 0 0-4-4l-10 10z" /><path d="m13.5 6.5 4 4" /></g>
    <g v-else-if="name === 'coffee'"><path d="M4.5 9.5h11V14a5 5 0 0 1-5 5h-1a5 5 0 0 1-5-5z" /><path d="M15.5 11h1.5a2.5 2.5 0 0 1 0 5h-1.8" /><path d="M8.5 3.5c-.7.9-.7 1.8 0 2.7M12 3.5c-.7.9-.7 1.8 0 2.7" /></g>
    <g v-else-if="name === 'link'"><path d="M10 14a4 4 0 0 0 5.66 0l3-3a4 4 0 0 0-5.66-5.66l-1 1" /><path d="M14 10a4 4 0 0 0-5.66 0l-3 3a4 4 0 0 0 5.66 5.66l1-1" /></g>
    <g v-else-if="name === 'copy'"><rect x="8" y="8" width="12" height="12" rx="2" /><path d="M16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2" /></g>
    <path v-else-if="name === 'check'" d="m5 12.5 4.5 4.5L19 7.5" />
    <g v-else-if="name === 'server'"><rect x="4" y="4" width="16" height="7" rx="2" /><rect x="4" y="13" width="16" height="7" rx="2" /><path d="M8 7.5h.01M8 16.5h.01" /></g>
    <g v-else-if="name === 'speaker'"><path d="M11 5 6.5 9H3.5v6h3l4.5 4z" /><path d="M15.5 8.5a5 5 0 0 1 0 7" /><path d="M18.5 5.5a9 9 0 0 1 0 13" /></g>
    <g v-else-if="name === 'info'"><circle cx="12" cy="12" r="8.5" /><path d="M12 11v5M12 8h.01" /></g>
    <g v-else-if="name === 'calendar'"><rect x="4" y="5" width="16" height="15" rx="2.5" /><path d="M4 10h16M9 3v4M15 3v4" /></g>
    <g v-else-if="name === 'grid'"><rect x="4" y="4" width="6.5" height="6.5" rx="1.5" /><rect x="13.5" y="4" width="6.5" height="6.5" rx="1.5" /><rect x="4" y="13.5" width="6.5" height="6.5" rx="1.5" /><rect x="13.5" y="13.5" width="6.5" height="6.5" rx="1.5" /></g>
    <path v-else-if="name === 'pulse'" d="M3 12h4l2.5-6 5 12 2.5-6h4" />
    <g v-else-if="name === 'chat'"><path d="M5.5 5h13a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H11l-4.5 3.5V17h-1a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2z" /><path d="M8.5 11h.01M12 11h.01M15.5 11h.01" /></g>
    <g v-else-if="name === 'fuel'"><path d="M4.5 20V5.5a2 2 0 0 1 2-2h5.5a2 2 0 0 1 2 2V20" /><path d="M3 20h12.5M4.5 10h9.5" /><path d="M14 8.5h1.5a2 2 0 0 1 2 2v5.5a1.5 1.5 0 0 0 3 0V8.5L18.5 6" /></g>
    <g v-else-if="name === 'sparkles'"><path d="M10 4.5c.6 3.9 2.6 5.9 6.5 6.5-3.9.6-5.9 2.6-6.5 6.5-.6-3.9-2.6-5.9-6.5-6.5 3.9-.6 5.9-2.6 6.5-6.5z" /><path d="M18.5 3v4.5M16.25 5.25h4.5" /><path d="M18.5 16.5v3.5M16.75 18.25h3.5" /></g>
    <g v-else-if="name === 'board'"><rect x="4" y="4" width="4.5" height="15" rx="1.2" /><rect x="9.75" y="4" width="4.5" height="9.5" rx="1.2" /><rect x="15.5" y="4" width="4.5" height="12" rx="1.2" /></g>
    <path v-else-if="name === 'list'" d="M9 6.5h11M9 12h11M9 17.5h11M4.5 6.5h.01M4.5 12h.01M4.5 17.5h.01" />
    <!-- The note's blocks (the card dialog's / menu): a heading, a numbered list, a task, a quote. -->
    <path v-else-if="name === 'heading'" d="M5.5 5.5v13M13.5 5.5v13M5.5 12h8M17 11l2.5-1.5v9" />
    <path v-else-if="name === 'list-ordered'" d="M10 6.5h10M10 12h10M10 17.5h10M4.5 5h1.2v3.5M4.3 13c0-1 2-1.4 2-2.4a1 1 0 0 0-2-.2M4.3 15.8h2v3.2h-2" />
    <g v-else-if="name === 'checklist'"><rect x="4.5" y="4.5" width="15" height="15" rx="3" /><path d="m8.5 12 2.5 2.5 4.5-5" /></g>
    <path v-else-if="name === 'quote'" d="M5.5 6.5v11M10 8h9M10 12h9M10 16h6" />
    <g v-else-if="name === 'image'"><rect x="4" y="5" width="16" height="14" rx="2.5" /><circle cx="9.5" cy="10" r="1.5" /><path d="m5 17 4.5-4.5 3 3 2.5-2.5 4.5 4.5" /></g>
    <g v-else-if="name === 'tools'" transform="translate(-.5 .5)"><path transform="rotate(45 12 12)" d="M13.6.99A4.6 4.6 0 0 1 13.8 9.53V21.5a1.8 1.8 0 0 1-3.6 0V9.53A4.6 4.6 0 0 1 10.4.99V5h3.2z" /><g transform="rotate(-45 12 12)"><path d="M12 1.4v8.8M12 13.8v2.8" /><rect x="10.3" y="16.6" width="3.4" height="6.8" rx="1.7" /></g></g>
    <g v-else-if="name === 'wifi-off'"><path d="M3.5 3.5l17 17" /><path d="M8.6 16.2a5 5 0 0 1 6.8 0" /><path d="M5 12.6a10 10 0 0 1 5-2.5M14.8 10.3a10 10 0 0 1 4.2 2.3" /><path d="M12 19.5h.01" /></g>
    <g v-else-if="name === 'lock'"><rect x="5" y="11" width="14" height="9" rx="2" /><path d="M8 11V8a4 4 0 0 1 8 0v3" /></g>
    <g v-else-if="name === 'flag'"><path d="M5 21V4" /><path d="M5 4.6c3.4-1.7 6.2 1.7 9.6.2 1.5-.7 2.9-1 4.4-.7v8.4c-1.5-.3-2.9 0-4.4.7-3.4 1.5-6.2-1.9-9.6-.2" /></g>
    <g v-else-if="name === 'shuffle'"><path d="M4 7h3.5c5 0 5 10 10 10H20" /><path d="M4 17h3.5c1.6 0 2.7-1 3.6-2.4M14 9.4c.9-1.4 2-2.4 3.5-2.4H20" /><path d="m17.5 4.5 2.5 2.5-2.5 2.5M17.5 14.5l2.5 2.5-2.5 2.5" /></g>
    <g v-else-if="name === 'clock'"><circle cx="12" cy="12" r="8.5" /><path d="M12 7.5V12l3 2" /></g>
    <g v-else-if="name === 'eye'"><path d="M2.5 12s3.5-6.5 9.5-6.5 9.5 6.5 9.5 6.5-3.5 6.5-9.5 6.5S2.5 12 2.5 12z" /><circle cx="12" cy="12" r="2.8" /></g>
    <g v-else-if="name === 'download'"><path d="M12 4v11" /><path d="m7.5 11 4.5 4.5 4.5-4.5" /><path d="M5 19.5h14" /></g>
    <g v-else-if="name === 'user'"><circle cx="12" cy="8.5" r="3.5" /><path d="M5.5 19.5a6.5 6.5 0 0 1 13 0" /></g>
    <g v-else-if="name === 'users'"><circle cx="9" cy="8.5" r="3" /><path d="M3.5 19a5.5 5.5 0 0 1 11 0" /><path d="M15.5 5.8a3 3 0 0 1 0 5.4" /><path d="M17.5 14.2a5.5 5.5 0 0 1 3 4.8" /></g>
    <g v-else-if="name === 'sun'"><circle cx="12" cy="12" r="4" /><path d="M12 3v2M12 19v2M3 12h2M19 12h2M5.6 5.6 7 7M17 17l1.4 1.4M18.4 5.6 17 7M7 17l-1.4 1.4" /></g>
    <path v-else-if="name === 'moon'" d="M19.5 14.2A7.8 7.8 0 0 1 9.8 4.5a7.8 7.8 0 1 0 9.7 9.7z" />
    <g v-else-if="name === 'monitor'"><rect x="3.5" y="4.5" width="17" height="11.5" rx="2" /><path d="M9 20h6M12 16v4" /></g>
    <g v-else-if="name === 'upload'"><path d="M12 15.5V4.5" /><path d="m7.5 9 4.5-4.5L16.500 9" /><path d="M5 19.5h14" /></g>
    <path v-else-if="name === 'more'" d="M6 12h.01M12 12h.01M18 12h.01" stroke-width="2.6" />
    <path v-else-if="name === 'grip'" d="M9 7h.01M15 7h.01M9 12h.01M15 12h.01M9 17h.01M15 17h.01" stroke-width="2.4" />
    <g v-else-if="name === 'bell'"><path d="M6 16.5V11a6 6 0 0 1 12 0v5.5l1.5 2h-15z" /><path d="M10 20.5a2.2 2.2 0 0 0 4 0" /></g>
    <g v-else-if="name === 'trash'"><path d="M5 7h14" /><path d="M9.500 7V5a1 1 0 0 1 1-1h3a1 1 0 0 1 1 1v2" /><path d="M7 7l.8 11.200A2 2 0 0 0 9.800 20h4.400a2 2 0 0 0 2-1.800L17 7" /></g>
    <g v-else-if="name === 'file'"><path d="M13.5 3.5H7.5a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2h9a2 2 0 0 0 2-2V8.5z" /><path d="M13.5 3.5v5h5" /></g>
    <g v-else-if="name === 'folder-open'"><path d="M3.5 17.5V7a2 2 0 0 1 2-2h4l2 2.5h5.5a2 2 0 0 1 2 2v1.3" /><path d="M3.5 17.5 6 11.8a1.5 1.5 0 0 1 1.4-.9h12.4a1 1 0 0 1 .9 1.4l-2.3 5.3a1.5 1.5 0 0 1-1.4.9H5a1.5 1.5 0 0 1-1.5-1z" /></g>
    <path v-else-if="name === 'minus'" d="M6 12h12" />
    <g v-else-if="name === 'files'"><path d="M14 3.5H8a2 2 0 0 0-2 2V16a2 2 0 0 0 2 2h8a2 2 0 0 0 2-2V7.5z" /><path d="M14 3.5v4h4" /><path d="M6 7H5a1.5 1.5 0 0 0-1.5 1.5V19A1.5 1.5 0 0 0 5 20.5h8.5A1.5 1.5 0 0 0 15 19v-1" /></g>
    <g v-else-if="name === 'source-control'"><circle cx="6.5" cy="5.5" r="2" /><circle cx="6.5" cy="18.5" r="2" /><circle cx="17.5" cy="8.5" r="2" /><path d="M6.5 7.5v9M17.5 10.5c0 4-5 3.5-9.5 6.5" /></g>
    <g v-else-if="name === 'commit'"><circle cx="12" cy="12" r="3.5" /><path d="M3 12h5.5M15.5 12H21" /></g>
    <g v-else-if="name === 'diff'"><path d="M7 4v11M4 7l3-3 3 3" /><path d="M17 20V9M14 17l3 3 3-3" /></g>
    <g v-else-if="name === 'collapse'"><rect x="8" y="8" width="12" height="12" rx="2" /><path d="M4 16V6a2 2 0 0 1 2-2h10M11.5 14h5" /></g>
    <path v-else-if="name === 'folder'" d="M3.5 7a2 2 0 0 1 2-2h4l2 2.5h7a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z" />
    <g v-else-if="name === 'bell-off'"><path d="M6.6 8.4A6 6 0 0 0 6 11v5.5l-1.5 2h12.3" /><path d="M9 5.8A6 6 0 0 1 18 11v4" /><path d="M10 20.5a2.2 2.2 0 0 0 4 0" /><path d="M4.5 4 20 19.5" /></g>
    <path v-else-if="name === 'filter'" d="M4 6h16M7 12h10M10 18h4" />
    <g v-else-if="name === 'skip'"><path d="M6 6.5v11l8-5.5z" /><path d="M18 6.5v11" /></g>
    <g v-else-if="name === 'layout'"><rect x="3.5" y="5" width="17" height="14" rx="2.5" /><path d="M11 5v14M11 12h9.5" /></g>
    <g v-else-if="name === 'split-right'"><rect x="3.5" y="5" width="17" height="14" rx="2.5" /><path d="M12 5v14" /></g>
    <g v-else-if="name === 'split-down'"><rect x="3.5" y="5" width="17" height="14" rx="2.5" /><path d="M3.5 12h17" /></g>
    <path v-else-if="name === 'maximize'" d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5" />
    <path v-else-if="name === 'minimize'" d="M9 4v5H4M15 4v5h5M9 20v-5H4M15 20v-5h5" />
    <!-- A lap: round and round again (the Turlar page). -->
    <path v-else-if="name === 'pause'" d="M9 6v12M15 6v12" />
    <path v-else-if="name === 'zap'" d="M13 3 5 13.5h6L10 21l8-10.5h-6z" />
    <!-- Where the terminal panel stands: along the window's bottom, as a card over the page, in a
         window of its own. -->
    <g v-else-if="name === 'panel-dock'"><rect x="3.5" y="5" width="17" height="14" rx="2.5" /><path d="M3.5 14h17" /></g>
    <g v-else-if="name === 'panel-float'"><rect x="3.5" y="5" width="17" height="14" rx="2.5" /><rect x="10.5" y="10.5" width="7" height="5.5" rx="1.2" /></g>
    <g v-else-if="name === 'panel-window'"><rect x="3.5" y="8.5" width="12.5" height="11" rx="2" /><path d="M8 5.5h10.5a2 2 0 0 1 2 2V15" /></g>
    <!-- A pin: a window kept above the others. -->
    <!-- One message to several tabs (the terminal panel's send box): a line that forks three ways. -->
    <path v-else-if="name === 'fan-out'" d="M4 12h6M10 12l8.5-5.5M10 12h9.5M10 12l8.5 5.5" />
    <g v-else-if="name === 'pin'"><path d="M9.5 4h5l-.8 5.5 3.3 3.3H7l3.3-3.3z" /><path d="M12 12.8V20" /></g>
    <!-- The return key: what is written is kept. -->
    <path v-else-if="name === 'enter'" d="M19 5v7a3 3 0 0 1-3 3H6M10 11l-4 4 4 4" />
    <!-- The terminal panel's project column, on its left. -->
    <g v-else-if="name === 'sidebar'"><rect x="3.5" y="5" width="17" height="14" rx="2.5" /><path d="M9.5 5v14" /></g>
    <!-- The team radio's mark, a tab it opened: a dot broadcasting both ways. -->
    <g v-else-if="name === 'phone'"><rect x="6.5" y="2.5" width="11" height="19" rx="2.6" /><path d="M10.5 18.2h3" /></g>
    <g v-else-if="name === 'radio'" stroke-width="2.1"><circle cx="12" cy="12" r="2.3" fill="currentColor" stroke="none" /><path d="M8.3 8.3a5.2 5.2 0 0 0 0 7.4M15.7 8.3a5.2 5.2 0 0 1 0 7.4M5.3 5.3a9.5 9.5 0 0 0 0 13.4M18.7 5.3a9.5 9.5 0 0 1 0 13.4" /></g>
    <g v-else-if="name === 'laps'"><path d="M17 3l3 3-3 3" /><path d="M4 11v-1a4 4 0 0 1 4-4h12" /><path d="M7 21l-3-3 3-3" /><path d="M20 13v1a4 4 0 0 1-4 4H4" /></g>
  </svg>
</template>
