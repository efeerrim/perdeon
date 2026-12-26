# Tools for the .rpm package and for the APT and DNF repository. Contains no program of Perdeon.
FROM fedora:44
RUN dnf -y install --setopt=install_weak_deps=False \
        createrepo_c dpkg-dev gnupg2 gzip rpm-build rpm-sign systemd-rpm-macros \
    && dnf clean all
