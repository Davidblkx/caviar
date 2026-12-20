// Query hooks for Complex Types (`/api/v1/types`) and their folders. Every key starts with
// "types", which is invalidated by the SSE `domain.changed` event the server sends after every change.

import { useMemo } from "react";
import { useMutation, useQuery, useQueryClient, type QueryClient } from "@tanstack/react-query";
import { api, call } from "../../api/client.ts";
import type { BatchCreateTypesRequest, CustomType, CustomTypeInput, TypeFolder, TypeFolderInput } from "../../api/types.ts";

/** The global types and, with `workflowId`, the types local to that workflow. */
export function useCustomTypes(workflowId?: string) {
  return useQuery({
    queryKey: workflowId ? ["types", "workflow", workflowId] : ["types", "global"],
    queryFn: () => call(api.GET("/api/v1/types", { params: { query: { workflow_id: workflowId } } })),
  });
}

/** The same types by id (empty while loading). */
export function useTypesById(workflowId?: string): Map<string, CustomType> {
  const types = useCustomTypes(workflowId);
  return useMemo(() => new Map((types.data ?? []).map((t) => [t.id, t])), [types.data]);
}

export function useTypeFolders() {
  return useQuery({
    queryKey: ["types", "folders"],
    queryFn: () => call(api.GET("/api/v1/type-folders")),
  });
}

/** Every type folder by id (empty while loading). */
export function useTypeFoldersById(): Map<string, TypeFolder> {
  const folders = useTypeFolders();
  return useMemo(() => new Map((folders.data ?? []).map((f) => [f.id, f])), [folders.data]);
}

function useInvalidateTypes() {
  const queryClient = useQueryClient();
  return () => void queryClient.invalidateQueries({ queryKey: ["types"] });
}

/** Puts a saved type in the cached lists that show it, until they are refetched. */
function cacheType(queryClient: QueryClient, saved: CustomType) {
  const lists = queryClient.getQueryCache().findAll({ queryKey: ["types"] });
  for (const { queryKey } of lists) {
    const [, scope, workflowId] = queryKey;
    if (scope !== "global" && scope !== "workflow") continue;
    if (saved.workflow_id && saved.workflow_id !== workflowId) continue;
    queryClient.setQueryData<CustomType[]>(queryKey, (list) =>
      list && (list.some((t) => t.id === saved.id) ? list.map((t) => (t.id === saved.id ? saved : t)) : [...list, saved]),
    );
  }
}

export function useCreateCustomType() {
  const queryClient = useQueryClient();
  const onSettled = useInvalidateTypes();
  return useMutation({
    onSuccess: (saved) => cacheType(queryClient, saved),
    mutationFn: (body: CustomTypeInput) => call(api.POST("/api/v1/types", { body })),
    onSettled,
  });
}

/** Makes a workflow-local type (and the local types it refers to) global. */
export function usePromoteCustomType() {
  const onSettled = useInvalidateTypes();
  return useMutation({
    mutationFn: ({ id, folder_id }: { id: string; folder_id: string | null }) =>
      call(api.POST("/api/v1/types/{id}/promote", { params: { path: { id } }, body: { folder_id } })),
    onSettled,
  });
}

/** Creates several (possibly nested) types atomically; `created[i]` matches `items[i]`. */
export function useBatchCreateCustomTypes() {
  const onSettled = useInvalidateTypes();
  return useMutation({
    mutationFn: (body: BatchCreateTypesRequest) => call(api.POST("/api/v1/types/batch", { body })),
    onSettled,
  });
}

export function useUpdateCustomType() {
  const queryClient = useQueryClient();
  const onSettled = useInvalidateTypes();
  return useMutation({
    onSuccess: (saved) => cacheType(queryClient, saved),
    mutationFn: ({ id, body }: { id: string; body: CustomTypeInput }) =>
      call(api.PUT("/api/v1/types/{id}", { params: { path: { id } }, body })),
    onSettled,
  });
}

export function useDeleteCustomType() {
  const onSettled = useInvalidateTypes();
  return useMutation({
    mutationFn: (id: string) => call(api.DELETE("/api/v1/types/{id}", { params: { path: { id } } })),
    onSettled,
  });
}

export function useMoveCustomTypeFolder() {
  const onSettled = useInvalidateTypes();
  return useMutation({
    mutationFn: ({ id, folder_id }: { id: string; folder_id: string | null }) =>
      call(api.PATCH("/api/v1/types/{id}/folder", { params: { path: { id } }, body: { folder_id } })),
    onSettled,
  });
}

export function useCreateTypeFolder() {
  const onSettled = useInvalidateTypes();
  return useMutation({
    mutationFn: (body: TypeFolderInput) => call(api.POST("/api/v1/type-folders", { body })),
    onSettled,
  });
}

/** Renames and/or moves a folder. */
export function useUpdateTypeFolder() {
  const onSettled = useInvalidateTypes();
  return useMutation({
    mutationFn: ({ id, body }: { id: string; body: TypeFolderInput }) =>
      call(api.PUT("/api/v1/type-folders/{id}", { params: { path: { id } }, body })),
    onSettled,
  });
}

/** Deletes a folder; its types and subfolders move up to its parent. */
export function useDeleteTypeFolder() {
  const onSettled = useInvalidateTypes();
  return useMutation({
    mutationFn: (id: string) => call(api.DELETE("/api/v1/type-folders/{id}", { params: { path: { id } } })),
    onSettled,
  });
}
