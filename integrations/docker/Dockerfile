# Build inside the verified, extracted Linux package for this architecture.
FROM python@sha256:168d3a5d10f2152f8e8d77b6843ac82c22a846cfefeef7afdf9aa630404e82a7
WORKDIR /opt/fabric
COPY install.py docker/init.py ./
RUN --mount=type=bind,target=/bundle python3 -IB -c 'import platform,runpy,pathlib; p=pathlib.Path("/bundle/install.py"); runpy.run_path(str(p))["unpack"](pathlib.Path.cwd(),platform.machine())'
ENV PATH="/opt/fabric/bin:${PATH}" NODE_ENV=production
USER 65534:65534
