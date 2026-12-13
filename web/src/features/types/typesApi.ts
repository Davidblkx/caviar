// Query hooks for global Complex Types (`/api/v1/types`). The "types" key is invalidated by
// the SSE `domain.changed` event the server sends after every change.

import { useMemo } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api, call } from "../../api/client.ts";
import type { BatchCreateTypesRequest, CustomType, CustomTypeInput } from "../../api/types.ts";

export function useCustomTypes() {
  return useQuery({
    queryKey: ["types"],
    queryFn: () => call(api.GET("/api/v1/types")),
  });
}

/** Every type by id (empty while loading). */
export function useTypesById(): Map<string, CustomType> {
  const types = useCustomTypes();
  return useMemo(() => new Map((types.data ?? []).map((t) => [t.id, t])), [types.data]);
}

function useInvalidateTypes() {
  const queryClient = useQueryClient();
  return () => void queryClient.invalidateQueries({ queryKey: ["types"] });
}

export function useCreateCustomType() {
  const onSettled = useInvalidateTypes();
  return useMutation({
    mutationFn: (body: CustomTypeInput) => call(api.POST("/api/v1/types", { body })),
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
  const onSettled = useInvalidateTypes();
  return useMutation({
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
