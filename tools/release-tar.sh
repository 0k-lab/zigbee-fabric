#!/bin/sh
# Never export the build account, filesystem ACLs or extended attributes.
set -eu
case "$(tar --version)" in
    bsdtar*)
        export COPYFILE_DISABLE=1
        exec tar --numeric-owner --uid 0 --gid 0 --no-acls --no-fflags --no-xattrs "$@" ;;
    *"GNU tar"*)
        exec tar --numeric-owner --owner=0 --group=0 --no-acls --no-xattrs --no-selinux "$@" ;;
    *) echo 'Release archives require GNU tar or bsdtar' >&2; exit 1 ;;
esac
