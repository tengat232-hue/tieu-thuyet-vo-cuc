#!/usr/bin/env perl
# serve.pl PORT              answers every GET with "<revision> <address of the client>"
# serve.pl PORT check PATH   exit 0 if that path answers 200
use strict; use warnings; use IO::Socket::INET;
my ($port, $check, $path) = @ARGV;
if ($check) {
  my $s = IO::Socket::INET->new(PeerAddr => "127.0.0.1:$port", Timeout => 2) or exit 1;
  print $s "GET $path HTTP/1.0\r\n\r\n"; my $line = <$s> // ""; exit($line =~ / 200 / ? 0 : 1);
}
$SIG{TERM} = sub { exit 0 };
my $server = IO::Socket::INET->new(LocalPort => $port, Listen => 64, ReuseAddr => 1) or die "port $port: $!";
my $status = $ENV{BROKEN} eq "$port" ? "500 broken" : "200 OK";
while (1) {
  my $c = $server->accept or next;
  my $peer = $c->peerhost // "?";
  while (my $h = <$c>) { last if $h =~ /^\r?\n$/ }
  my $body = "$ENV{REVISION} $peer\n";
  print $c "HTTP/1.0 $status\r\nContent-Length: " . length($body) . "\r\nConnection: close\r\n\r\n$body"; close $c;
}
