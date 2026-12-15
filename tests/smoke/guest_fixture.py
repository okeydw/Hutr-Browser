import os
import subprocess
import uuid


PORT = 18491


def start_guest_fixture(profile, pages):
    server = r"""
        use strict;
        use IO::Select;
        use IO::Socket::INET;
        $SIG{PIPE} = 'IGNORE';
        alarm 120;
        my ($port, %pages) = @ARGV;
        my @submissions;
        my $server = IO::Socket::INET->new(LocalAddr => '127.0.0.1', LocalPort => $port,
                                           Listen => 8, ReuseAddr => 1) or die $!;
        while (my $client = $server->accept()) {
            next unless IO::Select->new($client)->can_read(2);
            my $request = <$client> // '';
            my ($method, $path) = split / /, $request;
            my $length = 0;
            while (<$client>) {
                last if /^\r?\n$/;
                $length = $1 if /^Content-Length:\s*(\d+)\s*$/i;
            }
            my ($status, $type, $body) = ('404 Not Found', 'text/plain', '');
            if ($method eq 'POST' && ($path eq '/submit' || $path eq '/file-echo') && $length > 0 && $length <= 2048) {
                my $form = '';
                if (read($client, $form, $length) == $length) {
                    if ($path eq '/file-echo') {
                        ($status, $body) = ('200 OK', $form);
                    } else {
                        push @submissions, $form;
                        ($status, $type, $body) = ('200 OK', 'text/html', '<title>Submitted</title>');
                    }
                }
            } elsif ($method eq 'GET' && $path eq '/submissions') {
                ($status, $body) = ('200 OK', join("\n", @submissions));
            } elsif ($method eq 'GET' && exists $pages{$path}) {
                ($status, $type, $body) = ('200 OK', 'text/html', $pages{$path});
            }
            print {$client} "HTTP/1.1 $status\r\nContent-Type: $type; charset=utf-8\r\nContent-Length: ",
                length($body), "\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", $body;
            close $client;
        }
    """
    runner = """
import os, subprocess, sys
from pathlib import Path
sys.path.insert(0, '/usr/lib/hutr')
from hutr_containerd import NAMESPACE, rootless_peer
sock = Path.home() / '.local/run/hutr/containerd.sock'
os.environ['XDG_RUNTIME_DIR'] = str(sock.parent / 'xdg')
cmd = ['nsenter', '--target', str(rootless_peer(sock)), '--user', '--mount', '--', 'ctr', '--address',
       str(sock), '--namespace', NAMESPACE, 'tasks', 'exec', '--detach', '--exec-id', 'hutr-webdriver-fixture',
       '--user', '1000:1000', 'hutr-' + sys.argv[1], '/usr/bin/perl', '-e', sys.argv[2], '--', *sys.argv[3:]]
subprocess.run(cmd, check=True, timeout=15)
"""
    prefix = ["wsl.exe", "-d", "Hutr-Runtime", "--user", "hutr", "--cd", "/", "--exec"] if os.name == "nt" else []
    routes = [value for route in pages.items() for value in route]
    subprocess.run([*prefix, "/usr/bin/python3", "-I", "-c", runner, str(uuid.UUID(profile)), server, str(PORT), *routes],
                   check=True, timeout=25)
