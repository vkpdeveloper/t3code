import { useAtomValue } from "@effect/atom-react";
import { groupBotArtifacts } from "@t3tools/client-runtime/bots";
import { formatRelativeTimeLabel } from "@t3tools/client-runtime/relative-time";
import type { BotArtifactEntry } from "@t3tools/contracts/bot";
import * as Atom from "effect/reactivity/Atom";
import { msg } from "gt-i18n";
import { Fragment, useRef } from "react";
import { type StackNavigationProp, useNavigation, useRoute } from "nitro-ui-navigation";
import { Platform } from "nitro-ui-core";
import { Image, Text, View } from "nitro-ui-renderer";
import { ImageLoader } from "nitro-ui-renderer/hybrids";

import { type MessageResolver, useMessages } from "../../i18n/messages.ts";
import { platformFetch } from "../../platform/globals.ts";
import type { BotRouteParams, DetailRoutes } from "../../routes.ts";
import { refreshAssetUrl, useAssetUrlState } from "../../state/assets.ts";
import type { EnvironmentBot } from "../../state/bots.ts";
import { useEnvironmentQuery } from "../../state/query.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import { Icon } from "../../ui/Icon.tsx";
import { MenuOverlay } from "../../ui/MenuButton.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { useSafeArea } from "../../ui/safeArea.ts";
import { useTheme } from "../../ui/theme.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import {
  alert,
  impactHaptic,
  mediaLibraryKind,
  saveToDownloads,
  shareUrl,
} from "../../ui/uikit.ts";
import {
  inferMediaMimeType,
  saveMediaUrlToLibrary,
  shareMediaUrl,
} from "../files/FilePreviews.tsx";
import { ListMessage } from "../forge/ForgeUI.tsx";
import { EllipsisMenu } from "../settings/EllipsisMenu.tsx";
import { useScreenSize } from "../thread/embedWidth.ts";
import { useNowMinuteMs } from "../usage/UsageLimits.tsx";
import { BotLoadState } from "./BotLoadState.tsx";
import { BotPage } from "./BotPage.tsx";
import { BotProfilePageList, CardRow } from "./BotProfilePageList.tsx";

const GRID_GAP = 6;
const GRID_COLUMNS = 3;
// The share sheet takes a file through memory, so a larger one goes as its link.
const MAX_SHARED_FILE_BYTES = 50 * 1024 * 1024;

export function BotFilesScreen() {
  const m = useMessages();
  return (
    <BotPage params={useRoute().params as BotRouteParams} title={() => m(msg("Files"))} scrolls>
      {(entry) => <BotFilesBody entry={entry} />}
    </BotPage>
  );
}

type FileAction = "open" | "share" | "save";
type OnFileAction = (action: FileAction, file: BotArtifactEntry) => void;

export const botFileName = (file: BotArtifactEntry) => file.path.split("/").at(-1) ?? file.path;

const fileResource = (entry: EnvironmentBot, file: BotArtifactEntry) => ({
  _tag: "media-file" as const,
  threadId: entry.bot.threadId,
  path: file.absolutePath,
});

function isLibraryMedia(file: BotArtifactEntry): boolean {
  const mimeType = inferMediaMimeType(file.path, "");
  return mimeType !== null && mediaLibraryKind(mimeType) !== null;
}

async function saveFileToDownloads(url: string, name: string, m: MessageResolver): Promise<void> {
  try {
    await saveToDownloads(url, name, m(msg`Saved to ${{ folder: "Downloads/T3 Code" }}`));
    impactHaptic();
  } catch (error: unknown) {
    alert(
      m(msg("Could not save file")),
      error instanceof Error ? error.message : m(msg("Try again.")),
    );
  }
}

function useFileActions(entry: EnvironmentBot): OnFileAction {
  const m = useMessages();
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  const sending = useRef(false);
  const send = async (action: "share" | "save", file: BotArtifactEntry) => {
    if (sending.current) return;
    sending.current = true;
    try {
      const url = await refreshAssetUrl(entry.environmentId, fileResource(entry, file));
      const media = { name: botFileName(file) };
      if (url === null) {
        alert(
          action === "save" ? m(msg("Could not save file")) : m(msg("Could not share file")),
          m(msg("The file could not be loaded. Reconnect and try again.")),
        );
      } else if (action === "save") {
        if (isLibraryMedia(file)) await saveMediaUrlToLibrary(url, media, m);
        else await saveFileToDownloads(url, media.name, m);
      } else if (file.sizeBytes > MAX_SHARED_FILE_BYTES) {
        shareUrl(url);
      } else {
        await shareMediaUrl(url, media, m);
      }
    } finally {
      sending.current = false;
    }
  };
  return (action, file) => {
    if (action !== "open") {
      void send(action, file);
      return;
    }
    navigation.push("ThreadFile", {
      environmentId: entry.environmentId,
      threadId: entry.bot.threadId,
      path: file.absolutePath,
    });
  };
}

function chunk<T>(items: ReadonlyArray<T>, size: number): ReadonlyArray<ReadonlyArray<T>> {
  return Array.from({ length: Math.ceil(items.length / size) }, (_, index) =>
    items.slice(index * size, (index + 1) * size),
  );
}

function BotFilesBody(props: { readonly entry: EnvironmentBot }) {
  const { entry } = props;
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const run = useFileActions(entry);
  const screen = useScreenSize();
  const insets = useSafeArea("left", "right");
  const nowMs = useNowMinuteMs();
  const artifactsAtom = serverEnvironment.botArtifacts({
    environmentId: entry.environmentId,
    input: { botId: entry.bot.id },
  });
  const artifacts = useEnvironmentQuery(artifactsAtom);
  const gridWidth = screen.width - insets.left - insets.right - 2 * rem(1);
  const tile = Math.floor((gridWidth - GRID_GAP * (GRID_COLUMNS - 1)) / GRID_COLUMNS);
  const loaded = artifacts.error === null ? artifacts.data : null;
  const folders = loaded === null ? [] : groupBotArtifacts(loaded.entries);
  // Each row of images and each file is a cell of its own, so only what is on screen loads.
  return (
    <BotProfilePageList query={artifactsAtom} gap={0}>
      {loaded === null ? <BotLoadState key="load" query={artifacts} /> : null}
      {loaded !== null && folders.length === 0 ? (
        <ListMessage
          key="empty"
          icon="folder"
          title={m(msg("No files yet"))}
          detail={m(msg("Files the bot makes show up here."))}
        />
      ) : null}
      {folders.map(({ folder, images, files }, folderIndex) => (
        <Fragment key={`folder:${folder}`}>
          {folder === "" ? null : (
            <View
              key="title"
              layout={{
                flexDirection: "row",
                alignItems: "center",
                gap: 6,
                paddingLeft: 4,
                paddingRight: 4,
                paddingTop: folderIndex === 0 ? 0 : rem(1.25),
                paddingBottom: 8,
              }}
            >
              <Icon name="folder" size={14} color={theme.muted} />
              <Text
                fontSize={size("caption")}
                fontWeight="medium"
                color={theme.muted}
                numberOfLines={1}
                ellipsizeMode="tail"
                layout={{ flex: 1, minWidth: 0 }}
              >
                {folder}
              </Text>
            </View>
          )}
          {tile > 0
            ? chunk(images, GRID_COLUMNS).map((row, rowIndex) => (
                <View
                  key={`images:${row[0]?.path}`}
                  layout={{
                    flexDirection: "row",
                    gap: GRID_GAP,
                    paddingTop: rowIndex === 0 ? 0 : GRID_GAP,
                  }}
                >
                  {row.map((file) => (
                    <ImageTile
                      key={file.path}
                      entry={entry}
                      file={file}
                      size={tile}
                      onAction={run}
                    />
                  ))}
                </View>
              ))
            : null}
          {files.map((file, index) => (
            <View key={file.path} layout={{ paddingTop: index === 0 && images.length > 0 ? 8 : 0 }}>
              <CardRow first={index === 0} last={index === files.length - 1}>
                <FileRow file={file} nowMs={nowMs} onAction={run} />
              </CardRow>
            </View>
          ))}
        </Fragment>
      ))}
      {loaded?.truncated === true ? (
        <Text
          key="truncated"
          fontSize={size("caption")}
          color={theme.muted}
          numberOfLines={0}
          layout={{ paddingLeft: 4, paddingRight: 4, paddingTop: rem(1.25) }}
        >
          {m(msg("Some files are not shown."))}
        </Text>
      ) : null}
    </BotProfilePageList>
  );
}

function fileMenu(m: MessageResolver, file: BotArtifactEntry) {
  return [
    { id: "open", title: m(msg({ context: "verb, opens a file" })`Open`) },
    { id: "share", title: m(msg({ context: "verb, shares a file" })`Share`) },
    // On iOS the share sheet saves other files.
    ...(Platform.OS === "android" || isLibraryMedia(file)
      ? [{ id: "save", title: m(msg({ context: "verb, saves an image to the phone" })`Save`) }]
      : []),
  ];
}

function isFileAction(id: string): id is FileAction {
  return id === "open" || id === "share" || id === "save";
}

// One loader per image revision, whatever its signed URL is by now, so a tile that scrolls back in
// draws without another download.
const thumbnails = new Map<string, { url: string; readonly loader: ImageLoader }>();
const MAX_THUMBNAILS = 60;
const thumbnailLoadedAtom = Atom.family((key: string) =>
  Atom.make(false).pipe(Atom.keepAlive, Atom.withLabel(`nitro:bot-file-loaded:${key}`)),
);

function thumbnailLoader(key: string, url: string): ImageLoader {
  const known = thumbnails.get(key);
  if (known !== undefined) {
    known.url = url;
    return known.loader;
  }
  if (thumbnails.size >= MAX_THUMBNAILS) thumbnails.delete(thumbnails.keys().next().value!);
  const loader = new ImageLoader(
    async () => {
      const response = await platformFetch(thumbnails.get(key)?.url ?? url);
      if (!response.ok) throw new Error(`Image request failed with ${response.status}`);
      const bytes = await response.arrayBuffer();
      appAtomRegistry.set(thumbnailLoadedAtom(key), true);
      return bytes;
    },
    { allowCaching: true },
  );
  thumbnails.set(key, { url, loader });
  return loader;
}

function ImageTile(props: {
  readonly entry: EnvironmentBot;
  readonly file: BotArtifactEntry;
  readonly size: number;
  readonly onAction: OnFileAction;
}) {
  const { entry, file, size } = props;
  const m = useMessages();
  const theme = useTheme();
  const asset = useAssetUrlState(entry.environmentId, fileResource(entry, file), file.modifiedAt);
  const key = `${entry.environmentId}:${file.absolutePath}:${file.modifiedAt ?? ""}`;
  // The icon holds the tile until the image arrives, and stays if it never does.
  const loaded = useAtomValue(thumbnailLoadedAtom(key));
  return (
    <View
      layout={{
        width: size,
        height: size,
        alignItems: "center",
        justifyContent: "center",
        overflow: "hidden",
      }}
      style={{ background: theme.groupedCard, cornerRadius: 12 }}
    >
      {loaded && asset._tag === "Success" ? null : (
        <Icon name="photo" size={24} color={theme.muted} />
      )}
      {asset._tag === "Success" ? (
        <Image
          image={thumbnailLoader(key, asset.url)}
          recyclingKey={key}
          resizeMode="cover"
          layout={{ position: "absolute", top: 0, left: 0, width: size, height: size }}
        />
      ) : null}
      <MenuOverlay
        items={fileMenu(m, file).map((item) => ({ ...item, group: "", on: false }))}
        accessibilityTitle={botFileName(file)}
        onPress={() => props.onAction("open", file)}
        onSelect={(id) => {
          if (isFileAction(id)) props.onAction(id, file);
        }}
      />
    </View>
  );
}

function FileRow(props: {
  readonly file: BotArtifactEntry;
  readonly nowMs: number;
  readonly onAction: OnFileAction;
}) {
  const { file } = props;
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const name = botFileName(file);
  return (
    <View layout={{ flexDirection: "row", alignItems: "center", paddingRight: 4 }}>
      <Pressable
        onPress={() => props.onAction("open", file)}
        layout={{
          flex: 1,
          minWidth: 0,
          minHeight: rem(3.5),
          flexDirection: "row",
          alignItems: "center",
          gap: rem(0.75),
          paddingLeft: rem(1),
          paddingTop: rem(0.75),
          paddingBottom: rem(0.75),
        }}
      >
        <Icon name="doc" size={20} color={theme.muted} />
        <View layout={{ flex: 1, minWidth: 0, gap: 2 }}>
          <Text
            fontSize={size("body")}
            color={theme.foreground}
            numberOfLines={1}
            ellipsizeMode="tail"
            iosRenderer="core-text"
          >
            {name}
          </Text>
          {file.modifiedAt === null ? null : (
            <Text fontSize={size("caption")} color={theme.muted} numberOfLines={1}>
              {formatRelativeTimeLabel(file.modifiedAt, m, props.nowMs)}
            </Text>
          )}
        </View>
      </Pressable>
      <EllipsisMenu
        accessibilityTitle={m(msg`More for ${{ name }}`)}
        items={fileMenu(m, file)}
        onSelect={(id) => {
          if (isFileAction(id)) props.onAction(id, file);
        }}
      />
    </View>
  );
}
