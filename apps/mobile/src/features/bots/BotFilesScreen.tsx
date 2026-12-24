import { groupBotArtifacts } from "@t3tools/client-runtime/bots";
import { formatRelativeTimeLabel } from "@t3tools/client-runtime/relative-time";
import { useNavigation, type StaticScreenProps } from "@react-navigation/native";
import type { BotArtifactEntry } from "@t3tools/contracts/bot";
import { Image } from "expo-image";
import { useGT, useMessages } from "gt-react-native";
import { useState } from "react";
import { Pressable, View } from "react-native";

import { SymbolView } from "../../components/ui/AppSymbol";
import { AppText as Text } from "../../components/ui/AppText";
import { EmptyState } from "../../components/ui/EmptyState";
import { ListSection } from "../../components/ui/ListSection";
import { Menu } from "../../components/ui/Menu";
import { assetImageSource } from "../../lib/assetImageSource";
import { useNowMinuteMs } from "../../lib/clock";
import { mediaLibraryKind } from "../../lib/saveToMediaLibrary";
import { useAssetUrlState } from "../../state/assets";
import type { EnvironmentBot } from "../../state/bots";
import { useEnvironmentQuery } from "../../state/query";
import { serverEnvironment } from "../../state/server";
import { fileRoutePathSegments } from "../files/filePath";
import { fileChipShareSource } from "../threads/fileChipMenu";
import { useFileChipShare } from "../threads/useFileChipShare";
import { BotLoadState } from "./BotLoadState";
import { BotPage } from "./BotPage";
import type { BotRouteParams } from "./botRoutes";

const GRID_GAP = 6;
const GRID_COLUMNS = 3;

const artifactsAtom = (entry: EnvironmentBot) =>
  serverEnvironment.botArtifacts({
    environmentId: entry.environmentId,
    input: { botId: entry.bot.id },
  });

export function BotFilesScreen(props: StaticScreenProps<BotRouteParams>) {
  const gt = useGT();
  return (
    <BotPage params={props.route.params} title={() => gt`Files`} refreshQuery={artifactsAtom}>
      {(entry) => <BotFilesBody entry={entry} />}
    </BotPage>
  );
}

type FileAction = "open" | "share" | "save";

function useFileActions(entry: EnvironmentBot) {
  const navigation = useNavigation();
  const share = useFileChipShare(entry.environmentId, entry.bot.threadId, "bot-files");
  return (action: FileAction, file: BotArtifactEntry) => {
    if (action === "open") {
      navigation.navigate("ThreadFile", {
        environmentId: String(entry.environmentId),
        threadId: String(entry.bot.threadId),
        path: fileRoutePathSegments(file.absolutePath),
      });
      return;
    }
    share({ fullPath: file.absolutePath }, action === "save" ? "save-to-library" : "share");
  };
}

function BotFilesBody(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const { entry } = props;
  const artifacts = useEnvironmentQuery(artifactsAtom(entry));
  const run = useFileActions(entry);
  const nowMs = useNowMinuteMs();
  // Sized from the grid's own width, so a split-view column or tablet pane fits three a row.
  const [gridWidth, setGridWidth] = useState(0);
  const tile = Math.floor((gridWidth - GRID_GAP * (GRID_COLUMNS - 1)) / GRID_COLUMNS);
  if (artifacts.error !== null || artifacts.data === null) {
    return <BotLoadState query={artifacts} />;
  }
  const folders = groupBotArtifacts(artifacts.data.entries);
  if (folders.length === 0) {
    return (
      <EmptyState
        variant="plain"
        title={gt`No files yet`}
        detail={gt`Files the bot makes show up here.`}
      />
    );
  }
  return (
    <>
      {folders.map((folder) => (
        <View key={folder.folder} className="gap-2">
          {folder.folder === "" ? null : (
            <View className="flex-row items-center gap-1.5 px-1">
              <SymbolView
                name="folder"
                size={14}
                tintColorClassName="accent-foreground-muted"
                type="monochrome"
              />
              <Text className="text-xs font-t3-medium text-foreground-muted" numberOfLines={1}>
                {folder.folder}
              </Text>
            </View>
          )}
          {folder.images.length > 0 ? (
            <View
              className="flex-row flex-wrap"
              style={{ gap: GRID_GAP }}
              onLayout={(event) => setGridWidth(event.nativeEvent.layout.width)}
            >
              {tile > 0
                ? folder.images.map((file) => (
                    <ImageTile
                      key={file.path}
                      entry={entry}
                      file={file}
                      size={tile}
                      onAction={run}
                    />
                  ))
                : null}
            </View>
          ) : null}
          {folder.files.length > 0 ? (
            <ListSection>
              {folder.files.map((file, index) => (
                <FileRow
                  key={file.path}
                  entry={entry}
                  file={file}
                  nowMs={nowMs}
                  first={index === 0}
                  onAction={run}
                />
              ))}
            </ListSection>
          ) : null}
        </View>
      ))}
      {artifacts.data.truncated ? (
        <Text className="px-1 text-xs text-foreground-muted">{gt`Some files are not shown.`}</Text>
      ) : null}
    </>
  );
}

function useFileMenu(entry: EnvironmentBot, file: BotArtifactEntry) {
  const gt = useGT();
  const source = fileChipShareSource({ fullPath: file.absolutePath }, entry.bot.threadId);
  return [
    { id: "open", title: gt({ context: "verb, opens a file" })`Open` },
    { id: "share", title: gt({ context: "verb, shares a file" })`Share` },
    // Only photos and videos have somewhere on the phone to be saved to.
    ...(source !== null && mediaLibraryKind(source.mimeType) !== null
      ? [{ id: "save", title: gt({ context: "verb, saves an image to the phone" })`Save` }]
      : []),
  ];
}

export const botFileName = (file: BotArtifactEntry) => file.path.split("/").at(-1) ?? file.path;

function isFileAction(id: string): id is FileAction {
  return id === "open" || id === "share" || id === "save";
}

function ImageTile(props: {
  readonly entry: EnvironmentBot;
  readonly file: BotArtifactEntry;
  readonly size: number;
  readonly onAction: (action: FileAction, file: BotArtifactEntry) => void;
}) {
  const menu = useFileMenu(props.entry, props.file);
  const resource = {
    _tag: "media-file" as const,
    threadId: props.entry.bot.threadId,
    path: props.file.absolutePath,
  };
  const asset = useAssetUrlState(props.entry.environmentId, resource, props.file.modifiedAt);
  // The icon holds the tile until the image draws, and stays if it never does.
  const [loaded, setLoaded] = useState(false);
  return (
    <Menu
      actions={menu}
      shouldOpenOnLongPress
      onPressAction={({ nativeEvent }) => {
        if (isFileAction(nativeEvent.event)) props.onAction(nativeEvent.event, props.file);
      }}
    >
      <Pressable
        accessibilityRole="imagebutton"
        accessibilityLabel={botFileName(props.file)}
        onPress={() => props.onAction("open", props.file)}
        className="items-center justify-center overflow-hidden rounded-xl bg-grouped-card"
        style={{ width: props.size, height: props.size }}
      >
        {loaded ? null : (
          <SymbolView
            name="photo"
            size={24}
            tintColorClassName="accent-foreground-muted"
            type="monochrome"
          />
        )}
        {asset._tag === "Success" ? (
          <Image
            source={assetImageSource(
              props.entry.environmentId,
              resource,
              asset.url,
              asset.fileRevision,
            )}
            recyclingKey={props.file.path}
            contentFit="cover"
            onLoad={() => setLoaded(true)}
            style={{ position: "absolute", top: 0, left: 0, width: props.size, height: props.size }}
          />
        ) : null}
      </Pressable>
    </Menu>
  );
}

function FileRow(props: {
  readonly entry: EnvironmentBot;
  readonly file: BotArtifactEntry;
  readonly nowMs: number;
  readonly first: boolean;
  readonly onAction: (action: FileAction, file: BotArtifactEntry) => void;
}) {
  const gt = useGT();
  const m = useMessages();
  const menu = useFileMenu(props.entry, props.file);
  const name = botFileName(props.file);
  return (
    <View
      className={
        props.first
          ? "flex-row items-center"
          : "flex-row items-center border-t border-border-subtle"
      }
    >
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={name}
        onPress={() => props.onAction("open", props.file)}
        className="min-h-14 min-w-0 flex-1 flex-row items-center gap-3 px-4 py-3 active:opacity-70"
      >
        <SymbolView
          name="doc"
          size={20}
          tintColorClassName="accent-foreground-muted"
          type="monochrome"
        />
        <View className="min-w-0 flex-1 gap-0.5">
          <Text className="text-base text-foreground" numberOfLines={1}>
            {name}
          </Text>
          {props.file.modifiedAt === null ? null : (
            <Text className="text-xs text-foreground-muted">
              {formatRelativeTimeLabel(props.file.modifiedAt, m, props.nowMs)}
            </Text>
          )}
        </View>
      </Pressable>
      <Menu
        actions={menu}
        onPressAction={({ nativeEvent }) => {
          if (isFileAction(nativeEvent.event)) props.onAction(nativeEvent.event, props.file);
        }}
      >
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={gt`More for ${{ name }}`}
          className="h-14 w-12 items-center justify-center active:opacity-60"
        >
          <SymbolView
            name="ellipsis"
            size={18}
            tintColorClassName="accent-foreground-muted"
            type="monochrome"
          />
        </Pressable>
      </Menu>
    </View>
  );
}
