/** The socket implementation registers its concrete endpoint type. Without that
 * implementation, ordinary file users cannot attach an endpoint to a descriptor
 * or a pathname. This type registry has no runtime storage. */
export interface SocketProvider {}
export type BoundSocket = SocketProvider extends {readonly local: infer Endpoint} ? Endpoint : never;

/** A description may release its existing attachment, but this read-only view
 * neither installs an endpoint nor expands who may write the attachment. */
export interface SocketReleaseView {
  readonly sock?: {released(): void; close(): void};
}
